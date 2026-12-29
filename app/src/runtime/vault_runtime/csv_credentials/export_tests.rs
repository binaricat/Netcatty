use super::*;
use netcatty_domain::importers::HostExport;

// A stale entry in an unrelated credential store must be ignored, even on deletion.
fn slot(path: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("ssh:file-passphrase:{:x}", Sha256::digest(path.as_bytes()))
}

fn fixture(directory: &Path, path: &str, bound: bool, save: Option<bool>) -> VaultRuntime {
    let mut vault = VaultRuntime::open_in_dir(directory.into(), true).unwrap();
    vault.snapshot.payload.keys.push(
        serde_json::from_value(serde_json::json!({
            "id":"ref", "label":"offline", "source":"reference", "type":"ED25519",
            "filePath":path, "privateKey":"", "category":"key", "created":1, "savePassphrase":save
        }))
        .unwrap(),
    );
    vault.snapshot.payload.hosts.push(Host {
        id: "test".into(),
        label: "fixture".into(),
        hostname: "vm.invalid".into(),
        username: "ops".into(),
        identity_file_paths: Some(vec![path.to_owned()]),
        identity_file_id: bound.then(|| "ref".into()),
        ..Default::default()
    });
    vault.save().unwrap();
    vault
}

fn export(vault: &VaultRuntime) -> HostExport {
    vault
        .reopen()
        .unwrap()
        .export_hosts_with_stats(ExportFormat::Csv)
        .unwrap()
}

fn decoded(report: &HostExport) -> Vec<(String, String)> {
    let result = CsvImporter.import_str(&report.text).unwrap();
    assert_eq!(result.hosts.len(), report.exported);
    result.csv_passphrases
}

#[test]
fn explicit_opt_out_blocks_old_slot_and_aliases_without_mutating_either() {
    let dir = tempfile::tempdir().unwrap();
    let path = r"C:\Fixture\id_test";
    let mut vault = fixture(dir.path(), path, false, Some(false));
    vault.snapshot.payload.hosts[0].identity_file_paths = Some(vec!["c:/fixture/ID_TEST".into()]);
    vault.save().unwrap();
    let cache = slot(&path_key(path));
    vault.store_secret(&cache, "stale").unwrap();
    vault.save_default_key_passphrase(path, "stale").unwrap();
    let result = export(&vault);
    assert!(decoded(&result).is_empty());
    assert!(!result.text.contains("stale"));
    assert_eq!(result.unreadable_passphrases, 0);
    assert_eq!(vault.load_secret(&cache).unwrap().as_deref(), Some("stale"));
    assert_eq!(
        vault.load_default_key_passphrase(path).unwrap().as_deref(),
        Some("stale")
    );
}

#[test]
fn conflicting_or_unreadable_values_warn_once_per_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = "C:/Fixture/id_test";
    let mut vault = fixture(dir.path(), path, false, Some(true));
    let mut second = vault.snapshot.payload.hosts[0].clone();
    second.id = "second".into();
    second.hostname = "second.invalid".into();
    vault.snapshot.payload.hosts.push(second);
    vault.save().unwrap();
    vault
        .store_secret("key:ref:passphrase", "valueA")
        .unwrap();
    for other in ["valueB", "enc:v1:djEwAAAAAAAAAAAAAAAAAAAAAA==", ""] {
        vault.save_default_key_passphrase(path, other).unwrap();
        let result = export(&vault);
        assert_eq!(result.exported, 2);
        assert_eq!(result.unreadable_passphrases, 1);
        assert!(decoded(&result).is_empty());
    }
}

#[test]
fn selected_key_wins_over_ambiguous_cache_and_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = "C:/Fixture/id_test";
    let vault = fixture(dir.path(), path, true, Some(true));
    vault
        .store_secret("key:ref:passphrase", "=own + 独立")
        .unwrap();
    vault.save_default_key_passphrase(path, "stale").unwrap();
    let result = export(&vault);
    assert_eq!(result.unreadable_passphrases, 0);
    assert_eq!(decoded(&result), vec![(path.into(), "=own + 独立".into())]);
    let other = tempfile::tempdir().unwrap();
    let mut target = VaultRuntime::open_in_dir(other.path().into(), true).unwrap();
    target
        .import_from_str(ImportFormat::Csv, &result.text)
        .unwrap();
    assert_eq!(
        target
            .reopen()
            .unwrap()
            .remembered_file_passphrase(path, &[])
            .unwrap()
            .as_deref(),
        Some("=own + 独立")
    );
}

#[test]
fn uninitialized_key_must_not_fall_back_to_path_or_stale_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = "C:/Fixture/id_test";
    let mut vault = fixture(dir.path(), path, true, None);
    vault.store_secret("key:ref:passphrase", "stale").unwrap();
    vault.save_default_key_passphrase(path, "shared").unwrap();
    let result = export(&vault);
    assert!(decoded(&result).is_empty());
    assert_eq!(result.unreadable_passphrases, 0);
    vault.snapshot.payload.hosts[0].identity_file_id = None;
    vault.save().unwrap();
    let result = export(&vault);
    assert_eq!(decoded(&result), vec![(path.into(), "shared".into())]);
    assert_eq!(result.unreadable_passphrases, 0);
}

#[test]
fn import_checks_every_alias_before_replacing_saved_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = "c:/fixture/id_test";
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let mut original = DefaultKeyPassphraseFile::default();
    original.entries.insert(path.into(), "matching".into());
    original
        .entries
        .insert(r"C:\Fixture\ID_TEST".into(), "old".into());
    vault.store_passphrase_file(&original).unwrap();
    let csv = format!("Label,Hostname/IP,Username,KeyPath,Passphrase\r\nFixture,a.invalid,ops,{path},matching\r\n");
    let result = vault.import_from_str(ImportFormat::Csv, &csv).unwrap();
    assert_eq!(result.hosts.len(), 1);
    assert!(result
        .warnings
        .iter()
        .any(|w| w.contains("Conflicting key passphrases")));
    assert_eq!(vault.load_passphrase_file().unwrap(), original);
    assert!(vault.load_secret(&slot(path)).unwrap().is_none());
    let report = export(&vault);
    assert!(decoded(&report).is_empty());
    assert_eq!(report.unreadable_passphrases, 1);
}

#[test]
fn failed_commit_rollback_restores_original_default_key_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    vault
        .save_default_key_passphrase("C:/prior", "prior")
        .unwrap();
    let original = vault.load_passphrase_file().unwrap();
    let mut changes = Vec::new();
    vault
        .remember_csv_passphrases(
            &[
                ("C:/first".into(), "one".into()),
                ("C:/second".into(), "two".into()),
            ],
            &mut changes,
            &mut Vec::new(),
        )
        .unwrap();
    assert_eq!(vault.load_passphrase_file().unwrap().entries.len(), 3);
    for (key, old) in changes.iter().rev() {
        vault.set_optional_host_secret(key, old.as_deref()).unwrap();
    }
    assert_eq!(vault.load_passphrase_file().unwrap(), original);
    for path in ["c:/first", "c:/second"] {
        assert!(vault.load_secret(&slot(path)).unwrap().is_none());
    }
}

#[test]
fn deleting_last_reference_forgets_aliases_but_preserves_unrelated_slots() {
    let dir = tempfile::tempdir().unwrap();
    let path = r"C:\Fixture\id_test";
    let mut vault = fixture(dir.path(), path, false, Some(true));
    let cache = slot(&path_key(path));
    vault.store_secret(&cache, "fixture").unwrap();
    vault.store_secret("key:ref:passphrase", "fixture").unwrap();
    vault.save_default_key_passphrase("c:/fixture/ID_TEST", "fixture").unwrap();
    vault.save_default_key_passphrase("c:/fixture/other", "keep").unwrap();
    assert_eq!(decoded(&export(&vault)).len(), 1);
    assert!(vault.delete_ssh_key("ref").unwrap());
    let saved = vault.reopen().unwrap();
    assert_eq!(saved.load_default_key_passphrase(path).unwrap(), None);
    assert_eq!(saved.load_secret(&cache).unwrap().as_deref(), Some("fixture"));
    assert_eq!(saved.load_secret("key:ref:passphrase").unwrap(), None);
    assert_eq!(saved.load_default_key_passphrase("C:/Fixture/OTHER").unwrap().as_deref(), Some("keep"));
    assert!(decoded(&export(&saved)).is_empty());
}

#[test]
fn deleting_reference_considers_new_alias_saved_by_another_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = "~/.ssh/fixture-delete-test";
    let home = dirs::home_dir().expect("UNVERIFIED: home directory unavailable for alias test");
    let absolute = home.join(".ssh").join("fixture-delete-test").to_string_lossy().into_owned();
    let mut vault = fixture(dir.path(), path, false, Some(true));
    let cache = slot(&path_key(path));
    vault.store_secret(&cache, "shared").unwrap();
    vault.save_default_key_passphrase(path, "shared").unwrap();
    let mut peer = vault.reopen().unwrap();
    let mut other = peer.payload().keys[0].clone();
    other.id = "peer".into();
    other.file_path = Some(absolute.clone());
    peer.insert_ssh_key(&other, None).unwrap();
    assert!(vault.delete_ssh_key("ref").unwrap());
    assert_eq!(vault.load_default_key_passphrase(&absolute).unwrap().as_deref(), Some("shared"));
    assert_eq!(vault.load_secret(&cache).unwrap().as_deref(), Some("shared"));
    // The stale peer still sees "ref" locally. Only the on-disk list is authoritative.
    assert!(peer.delete_ssh_key("peer").unwrap());
    let saved = peer.reopen().unwrap();
    assert!(saved.payload().keys.is_empty());
    assert_eq!(saved.load_default_key_passphrase(path).unwrap(), None);
    assert_eq!(saved.load_secret(&cache).unwrap().as_deref(), Some("shared"));
}

#[test]
fn deleting_reference_rolls_back_shared_map_and_key_when_key_secret_is_locked() {
    struct LockedCache(MemorySecretStore);
    impl SecretStore for LockedCache {
        fn get_secret(&self, key: &str) -> Result<Option<String>, DomainError> {
            self.0.get_secret(key)
        }
        fn set_secret(&self, key: &str, value: &str) -> Result<(), DomainError> {
            self.0.set_secret(key, value)
        }
        fn delete_secret(&self, key: &str) -> Result<(), DomainError> {
            if key == "key:ref:passphrase" {
                return Err(DomainError::SecretStore("Fixture storage locked".into()));
            }
            self.0.delete_secret(key)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = "C:/Fixture/locked";
    drop(fixture(dir.path(), path, true, Some(true)));
    let mut vault = VaultRuntime::open_with_store(
        FileVaultStore::with_dir(dir.path().into()),
        Arc::new(LockedCache(MemorySecretStore::default())),
    ).unwrap();
    vault.store_secret("key:ref:passphrase", "fixture").unwrap();
    vault.store_secret(&slot(&path_key(path)), "fixture").unwrap();
    vault.save_default_key_passphrase(path, "fixture").unwrap();
    let purge = netcatty_transport::types::PassphraseOutcome::Purge {
        key_id: Some("ref".into()), key_path: Some(path.into()),
    };
    assert!(vault.apply_ssh_passphrase_outcome(purge).is_err());
    assert_eq!(vault.load_default_key_passphrase(path).unwrap().as_deref(), Some("fixture"));
    assert_eq!(vault.load_secret("key:ref:passphrase").unwrap().as_deref(), Some("fixture"));
    assert!(vault.delete_ssh_key("ref").is_err());
    let saved = vault.reopen().unwrap();
    assert_eq!(saved.payload().keys[0].id, "ref");
    assert_eq!(saved.payload().hosts[0].identity_file_id.as_deref(), Some("ref"));
    assert_eq!(saved.load_default_key_passphrase(path).unwrap().as_deref(), Some("fixture"));
    assert_eq!(saved.load_secret("key:ref:passphrase").unwrap().as_deref(), Some("fixture"));
}

#[test]
fn ssh_prompt_purges_then_remembers_all_file_aliases_without_stale_csv_values() {
    use netcatty_transport::types::PassphraseOutcome::{Purge, Remember};
    let dir = tempfile::tempdir().unwrap();
    let path = r"C:\Fixture\id_test";
    let alias = "c:/fixture/ID_TEST";
    let mut vault = fixture(dir.path(), path, false, Some(true));
    let cache = slot(&path_key(path));
    vault.store_secret(&cache, "old").unwrap();
    vault.store_secret("key:ref:passphrase", "old").unwrap();
    vault.save_default_key_passphrase(alias, "old").unwrap();
    vault.save_default_key_passphrase("C:/Fixture/other", "keep").unwrap();
    let mut peer = vault.reopen().unwrap();
    let mut other = peer.payload().keys[0].clone();
    other.id = "alias".into();
    other.file_path = Some(alias.into());
    peer.insert_ssh_key(&other, Some("old")).unwrap();
    let updated = vault.apply_ssh_passphrase_outcome(Purge {
        key_id: Some("ref".into()), key_path: Some(path.into()),
    }).unwrap();
    assert_eq!(updated.len(), 2);
    let saved = vault.reopen().unwrap();
    assert!(saved.payload().keys.iter().all(|k| k.save_passphrase == Some(false)));
    assert_eq!(saved.remembered_file_passphrase(alias, &saved.payload().keys).unwrap(), None);
    assert_eq!(saved.load_default_key_passphrase(alias).unwrap(), None);
    assert_eq!(saved.load_secret(&cache).unwrap().as_deref(), Some("old"));
    for field in ["key:ref:passphrase", "key:alias:passphrase"] {
        assert_eq!(saved.load_secret(field).unwrap(), None);
    }
    assert!(decoded(&export(&saved)).is_empty());

    let updated = vault.apply_ssh_passphrase_outcome(Remember {
        key_id: None, key_path: Some(alias.into()),
        passphrase: zeroize::Zeroizing::new("corrected-synthetic".into()),
    }).unwrap();
    assert_eq!(updated.len(), 2);
    assert!(vault.to_ui_subpages().keychain.key_save_passphrase["ref"]);
    let saved = vault.reopen().unwrap();
    for key in &saved.payload().keys {
        assert_eq!(key.save_passphrase, Some(true));
        assert_eq!(saved.key_passphrase_for_edit(key).unwrap(), "corrected-synthetic");
    }
    assert_eq!(saved.remembered_file_passphrase(path, &saved.payload().keys).unwrap().as_deref(), Some("corrected-synthetic"));
    assert_eq!(saved.load_default_key_passphrase("C:/Fixture/other").unwrap().as_deref(), Some("keep"));
    assert_eq!(decoded(&export(&saved))[0].1, "corrected-synthetic");
    assert!(!std::fs::read_to_string(dir.path().join("vault.json")).unwrap().contains("corrected-synthetic"));
}

#[test]
fn ssh_prompt_does_not_restore_a_deleted_reference_or_discard_other_key_material() {
    use netcatty_transport::types::PassphraseOutcome::{Purge, Remember};
    let dir = tempfile::tempdir().unwrap();
    let path = "C:/Fixture/removed";
    let mut vault = fixture(dir.path(), path, true, Some(false));
    let key = vault.import_ssh_key_full(
        "Inline", "synthetic-private", None, None, None, None, false,
    ).unwrap();
    let mut peer = vault.reopen().unwrap();
    peer.delete_ssh_key("ref").unwrap();
    let changed = vault.apply_ssh_passphrase_outcome(Remember {
        key_id: Some("ref".into()), key_path: Some(path.into()),
        passphrase: zeroize::Zeroizing::new("obsolete".into()),
    }).unwrap();
    assert!(changed.is_empty());
    assert_eq!(vault.load_secret("key:ref:passphrase").unwrap(), None);
    assert_eq!(vault.load_default_key_passphrase(path).unwrap(), None);
    let field = format!("key:{}:passphrase", key.id);
    vault.apply_ssh_passphrase_outcome(Remember {
        key_id: Some(key.id.clone()), key_path: None,
        passphrase: zeroize::Zeroizing::new("synthetic-inline".into()),
    }).unwrap();
    let current = vault.reopen().unwrap();
    assert_eq!(current.payload().keys.len(), 1);
    assert_eq!(current.payload().keys[0].save_passphrase, Some(true));
    assert_eq!(current.load_secret(&field).unwrap().as_deref(), Some("synthetic-inline"));
    let disk = std::fs::read_to_string(dir.path().join("vault.json")).unwrap();
    assert!(!disk.contains("synthetic-private") && !disk.contains("synthetic-inline"));
    assert_eq!(current.payload().keys[0].extras["gpuiKeyPrivateKey"], true);
    vault.apply_ssh_passphrase_outcome(Purge { key_id: Some(key.id), key_path: None }).unwrap();
    let current = vault.reopen().unwrap();
    assert_eq!(current.payload().keys[0].private_key, "synthetic-private");
    assert_eq!(current.payload().keys[0].save_passphrase, Some(false));
    assert_eq!(current.load_secret(&field).unwrap(), None);

    let mut peer = current;
    let mut data = peer.payload().clone();
    data.keys[0].private_key = "replacement-private".into();
    peer.replace_payload(data).unwrap();
    let changed = vault.apply_ssh_passphrase_outcome(Remember {
        key_id: Some(peer.payload().keys[0].id.clone()), key_path: None,
        passphrase: zeroize::Zeroizing::new("obsolete".into()),
    }).unwrap();
    assert!(changed.is_empty());
    assert_eq!(peer.load_secret(&field).unwrap(), None);
    assert_eq!(peer.reopen().unwrap().payload().keys[0].private_key, "replacement-private");

    let id = peer.payload().keys[0].id.clone();
    peer.delete_secret(&format!("key:{id}:private-key")).unwrap();
    let mut missing = peer.reopen().unwrap();
    assert!(missing.payload().keys[0].private_key.is_empty());
    let changed = missing.apply_ssh_passphrase_outcome(Remember {
        key_id: Some(id), key_path: None,
        passphrase: zeroize::Zeroizing::new("obsolete".into()),
    }).unwrap();
    assert!(changed.is_empty());
    assert_eq!(missing.load_secret(&field).unwrap(), None);
}

#[test]
fn ssh_prompt_default_file_works_without_a_vault_key_record() {
    use netcatty_transport::types::PassphraseOutcome::{Purge, Remember};
    let dir = tempfile::tempdir().unwrap();
    let mut vault = VaultRuntime::open_in_dir(dir.path().into(), true).unwrap();
    let path = "C:/Fixture/default";
    let cache = slot(&path_key(path));
    vault.store_secret(&cache, "stale").unwrap();
    let updated = vault.apply_ssh_passphrase_outcome(Remember {
        key_id: None, key_path: Some(path.into()),
        passphrase: zeroize::Zeroizing::new("replacement".into()),
    }).unwrap();
    assert!(updated.is_empty());
    assert_eq!(vault.load_secret(&cache).unwrap().as_deref(), Some("stale"));
    assert_eq!(vault.remembered_file_passphrase(path, &[]).unwrap().as_deref(), Some("replacement"));
    vault.apply_ssh_passphrase_outcome(Purge {
        key_id: None, key_path: Some(path.into()),
    }).unwrap();
    assert_eq!(vault.remembered_file_passphrase(path, &[]).unwrap(), None);
    assert!(vault.payload().keys.is_empty());
}
