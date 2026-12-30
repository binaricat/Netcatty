use super::*;
use serde_json::json;

#[test]
fn local_reset_revokes_only_local_file_access_and_rolls_back_on_failure() {
    let root = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let target = external.path().join("fixture.conf");
    let original = "# external file\nHost demo\n    HostName demo.invalid\n";
    fs::write(&target, original).unwrap();
    let mut vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
    vault.import_managed_ssh(&target, original, None).unwrap();
    let registry = root.path().join("managed-ssh-files.json");
    let prior = fs::read(&registry).unwrap();
    let mut downloaded = vault.payload().clone();
    assert_ne!(prior, b"{}");
    let result = vault.clear_local_collections(|| {
        assert_eq!(fs::read(&registry).unwrap(), b"{}");
        Err(DomainError::Storage(
            "synthetic sync storage failure".into(),
        ))
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&registry).unwrap(), prior);
    assert_eq!(vault.reopen().unwrap().payload().hosts, downloaded.hosts);
    assert_eq!(fs::read_to_string(&target).unwrap(), original);

    vault.clear_local_collections(|| Ok(())).unwrap();
    assert_eq!(fs::read(&registry).unwrap(), b"{}");
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
    // A remote document can restore the original source ID and path. It
    // must not silently restore permission to overwrite that local file.
    downloaded.hosts[0].port = Some(2222);
    let mut restored = vault.reopen().unwrap();
    restored.replace_payload(downloaded).unwrap();
    restored.update_managed_files().unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), original);
}

#[test]
fn local_reset_normalizes_forwarding_status_but_rejects_real_edits() {
    use netcatty_domain::models::PortForwardStatus;
    for status in ["active", "connecting"] {
        let root = tempfile::tempdir().unwrap();
        let vault = VaultRuntime::open_in_dir(root.path().to_owned(), true).unwrap();
        vault
            .store
            .edit_snapshot_fields(|doc| {
                doc["payload"]["portForwardingRules"] = json!([{
                    "id":"example","type":"dynamic","label":"test","localPort":10001,
                    "bindAddress":"127.0.0.1","createdAt":123,"status":status,"error":"old"
                }]);
                Ok(())
            })
            .unwrap();
        let mut stale = vault.reopen().unwrap();
        assert_eq!(
            stale.payload().port_forwarding_rules[0].status,
            PortForwardStatus::Inactive
        );
        assert!(stale.payload().port_forwarding_rules[0].error.is_none());
        vault
            .store
            .edit_snapshot_fields(|doc| {
                doc["payload"]["portForwardingRules"][0]["localPort"] = json!(10002);
                Ok(())
            })
            .unwrap();
        assert!(matches!(
            stale.clear_local_collections(|| panic!("stale confirmation")),
            Err(DomainError::SyncBlocked(_))
        ));
        let mut current = vault.reopen().unwrap();
        assert_eq!(current.payload().port_forwarding_rules[0].local_port, 10002);
        current.clear_local_collections(|| Ok(())).unwrap();
        assert!(current
            .reopen()
            .unwrap()
            .payload()
            .port_forwarding_rules
            .is_empty());
    }
}
