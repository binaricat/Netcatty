use super::*;

fn registered(root: &Path, file: &Path) -> VaultRuntime {
    let mut vault = VaultRuntime::open_in_dir(root.into(), true).unwrap();
    let raw = "Host a\n  HostName old.invalid\n";
    fs::write(file, raw).unwrap();
    vault
        .import_managed_ssh(file, raw, Some("Team/Ops"))
        .unwrap();
    vault.update_managed_files().unwrap();
    vault
}

#[test]
fn shared_group_rename_editor_and_unmanage_preserve_foreign_file() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    // Simulate a pre-existing Electron source. The native writer has no grant.
    fs::remove_file(registry_path(root.path())).unwrap();
    let initial = fs::read(&path).unwrap();
    let source = vault.payload().extras["managedSources"][0].clone();
    vault.save_group_settings("Team", "Lab", None).unwrap();
    assert_eq!(
        vault.payload().extras["managedSources"][0]["groupName"],
        "Lab/Ops"
    );
    let mut host = vault.payload().hosts[0].clone();
    host.id = "new".into();
    host.hostname = "new.invalid".into();
    host.group = Some("Lab/Ops/Nested".into());
    host.label = "New server".into();
    host.managed_source_id = None;
    vault.save_edited_host(host.clone(), None).unwrap();
    let edited = vault
        .payload()
        .hosts
        .iter()
        .find(|h| h.id == "new")
        .unwrap();
    assert_eq!(edited.managed_source_id.as_deref(), source["id"].as_str());
    assert_eq!(edited.label, "Newserver");
    host.group = Some("Lab/Other".into());
    host.managed_source_id = source["id"].as_str().map(str::to_owned);
    vault.save_edited_host(host, None).unwrap();
    assert!(vault
        .payload()
        .hosts
        .iter()
        .find(|h| h.id == "new")
        .unwrap()
        .managed_source_id
        .is_none());
    vault.unmanage_ssh_group("Lab/Ops").unwrap();
    let vault = vault.reopen().unwrap();
    assert_eq!(
        vault.payload().extras["managedSources"],
        serde_json::json!([])
    );
    assert!(vault
        .payload()
        .hosts
        .iter()
        .all(|h| h.managed_source_id.is_none()));
    assert_eq!(fs::read(path).unwrap(), initial);
}

#[test]
fn cloud_or_backup_cannot_replace_registered_file_or_attach_foreign_hosts() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    let initial = fs::read(&path).unwrap();
    let source = vault.payload().extras["managedSources"].clone();
    let mut incoming = vault.portable_payload().unwrap();
    assert!(!incoming.extras.contains_key("managedSources"));
    assert!(incoming.hosts[0].managed_source_id.is_none());
    let mut added = incoming.hosts[0].clone();
    added.id = "forged".into();
    added.hostname = "forged.invalid".into();
    added.managed_source_id = source[0]["id"].as_str().map(str::to_owned);
    incoming.hosts.push(added);
    incoming.extras.insert("managedSources".into(),serde_json::json!([{"id":"remote","filePath":"not-approved","groupName":"Cloud","type":"ssh_config"}]));
    vault.replace_payload(incoming).unwrap();
    assert_eq!(vault.payload().extras["managedSources"], source);
    assert!(vault.payload().hosts[1].managed_source_id.is_none());
    assert_eq!(
        vault.payload().hosts[0].managed_source_id.as_deref(),
        source[0]["id"].as_str()
    );
    let mut replaced = vault.payload().clone();
    replaced.hosts[0].hostname = "modified.invalid".into();
    vault.replace_payload(replaced).unwrap();
    vault.update_managed_files().unwrap();
    assert_eq!(
        vault.payload().extras["managedSources"],
        serde_json::json!([])
    );
    assert!(vault
        .payload()
        .hosts
        .iter()
        .all(|h| h.managed_source_id.is_none()));
    assert!(read_registry(root.path()).unwrap().is_empty());
    assert_eq!(fs::read(path).unwrap(), initial);
}

#[test]
fn ordinary_json_import_never_joins_existing_managed_group() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    let initial = fs::read(&path).unwrap();
    let mut added = vault.payload().hosts[0].clone();
    added.id = "incoming".into();
    added.hostname = "incoming.invalid".into();
    let raw = serde_json::json!({"hosts":[added]}).to_string();
    let result = vault
        .import_from_str(ImportFormat::NetcattyJson, &raw)
        .unwrap();
    assert_eq!(result.hosts.len(), 1);
    assert!(result.hosts[0].managed_source_id.is_none());
    assert_eq!(fs::read(path).unwrap(), initial);
}

#[test]
fn ordinary_import_cannot_fill_a_missing_managed_jump() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    let mut managed = vault.payload().hosts[0].clone();
    managed.host_chain =
        Some(serde_json::from_value(serde_json::json!({"hostIds":["missing"]})).unwrap());
    vault.upsert_host(managed).unwrap();
    let initial = fs::read(&path).unwrap();
    let raw = r#"{"hosts":[{"id":"missing","label":"jump","hostname":"jump.invalid"}]}"#;
    assert!(vault
        .import_from_str(ImportFormat::NetcattyJson, raw)
        .is_err());
    assert_eq!(vault.payload().hosts.len(), 1);
    assert_eq!(fs::read(path).unwrap(), initial);
}

#[test]
fn managed_picker_reauthorizes_same_binding_without_reimport_or_write() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    fs::remove_file(registry_path(root.path())).unwrap();
    let initial = fs::read(&path).unwrap();
    let before = vault.payload().clone();
    let id = before.hosts[0].managed_source_id.clone().unwrap();
    let selected = ManagedSelection::read(&path).unwrap();
    let parsed = OpenSshConfigImporter::default()
        .import_str(&selected.text())
        .unwrap();
    let (result, group) = vault
        .commit_managed_ssh(selected, Some("Unrelated"), parsed)
        .unwrap();
    assert!(result.hosts.is_empty());
    assert_eq!(group.as_deref(), Some("Team/Ops"));
    assert_eq!(vault.payload(), &before);
    vault.update_managed_files().unwrap();
    assert_eq!(fs::read(&path).unwrap(), initial);
    assert!(read_registry(root.path()).unwrap().contains_key(&id));
    assert!(vault
        .import_managed_ssh(&path, std::str::from_utf8(&initial).unwrap(), None)
        .is_err());
    let mut reopened = vault.reopen().unwrap();
    let mut edited = reopened.payload().hosts[0].clone();
    edited.port = Some(2121);
    reopened.save_edited_host(edited, None).unwrap();
    assert!(fs::read_to_string(&path).unwrap().contains("Port 2121"));
    reopened.unmanage_ssh_group("Team/Ops").unwrap();
    assert!(read_registry(root.path()).unwrap().is_empty());
}

#[test]
fn managed_picker_rejects_changed_or_ambiguous_blocks_and_checks_first_write() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    fs::remove_file(registry_path(root.path())).unwrap();
    let initial = fs::read_to_string(&path).unwrap();
    let selected = ManagedSelection::read(&path).unwrap();
    fs::write(&path, format!("\u{feff}{initial}")).unwrap();
    let parsed = OpenSshConfigImporter::default()
        .import_str(&initial)
        .unwrap();
    assert!(vault.commit_managed_ssh(selected, None, parsed).is_err());
    for changed in [
        initial.replace("old.invalid", "new.invalid"),
        initial.repeat(2),
        initial.replace("# END NETCATTY MANAGED", ""),
    ] {
        fs::write(&path, &changed).unwrap();
        assert!(vault.import_managed_ssh(&path, &changed, None).is_err());
        assert!(read_registry(root.path()).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
    }
    fs::write(&path, &initial).unwrap();
    vault.import_managed_ssh(&path, &initial, None).unwrap();
    let external = format!("{initial}# changed before first edit\n");
    fs::write(&path, &external).unwrap();
    vault
        .store
        .edit_snapshot(|s| {
            s.payload.hosts[0].port = Some(2223);
            Ok(())
        })
        .unwrap();
    assert!(vault.update_managed_files().is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), external);
}

#[test]
fn ordinary_ssh_import_and_cloud_cannot_reauthorize_an_existing_binding() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("config");
    let mut vault = registered(root.path(), &path);
    fs::remove_file(registry_path(root.path())).unwrap();
    let initial = fs::read_to_string(&path).unwrap();
    vault
        .import_from_str(ImportFormat::OpenSshConfig, &initial)
        .unwrap();
    vault.replace_payload(vault.payload().clone()).unwrap();
    vault.update_managed_files().unwrap();
    assert!(read_registry(root.path()).unwrap().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
}

/// A legacy Electron vault can contain a dangling source ID even before a
/// native import/sync. An explicit file choice should recover that host, but
/// must not steal an endpoint from another still-defined source.
#[test]
fn explicit_managed_import_adopts_orphaned_host_without_stealing_active_source() {
    let root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let active_path = data.path().join("active");
    let orphan_path = data.path().join("config");
    let mut vault = registered(root.path(), &active_path);
    let active = vault.payload().hosts[0].clone();
    let active_bytes = fs::read(&active_path).unwrap();
    let mut orphan = active.clone();
    orphan.id = "legacy-orphan".into();
    orphan.label = "legacy".into();
    orphan.hostname = "orphan.invalid".into();
    orphan.group = Some("Legacy - Managed".into());
    orphan.managed_source_id = Some("missing-source".into());
    vault.store.edit_snapshot(|snap| {
        snap.payload.hosts.push(orphan.clone());
        Ok(())
    }).unwrap();
    let mut vault = vault.reopen().unwrap();
    let raw = "Host legacy\n  HostName orphan.invalid\nHost a\n  HostName old.invalid\n";
    fs::write(&orphan_path, raw).unwrap();
    let result = vault.import_managed_ssh(&orphan_path, raw, None).unwrap();
    assert_eq!(result.hosts.len(), 1);
    assert_eq!(result.hosts[0].id, orphan.id);
    let claimed = result.hosts[0].managed_source_id.as_ref().unwrap();
    assert_ne!(claimed, "missing-source");
    assert_eq!(vault.payload().hosts.len(), 2);
    assert_eq!(vault.payload().hosts[0].managed_source_id, active.managed_source_id);
    vault.update_managed_files().unwrap();
    assert_eq!(fs::read(&active_path).unwrap(), active_bytes);
    let mut reopened = vault.reopen().unwrap();
    assert!(reopened.payload().extras["managedSources"].as_array().unwrap().iter().any(|row| row["id"].as_str() == Some(claimed.as_str())));
    reopened.update_managed_files().unwrap();
    assert!(fs::read_to_string(&orphan_path).unwrap().contains("orphan.invalid"));
}
