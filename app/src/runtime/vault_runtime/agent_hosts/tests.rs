use super::*;

#[test]
fn catty_hosts_keychain_reopen_duplicates_clear_and_remove() {
    let root = tempfile::tempdir().unwrap();
    let store = FileVaultStore::with_dir(root.path().to_owned());
    let secrets = Arc::new(MemorySecretStore::default());
    let open = || VaultRuntime::open_with_store(store.clone(), secrets.clone()).unwrap();
    let mut vault = open();
    let mut args = json!({"hosts":[{"host":"a.invalid","password":"fixture-A","keyPath":"/tmp/agent.key","passphrase":"fixture-B"}],"dryRun":true});
    let create = "vault_hosts_create";
    let update = "vault_hosts_update";
    let preview = vault.edit_agent_host(create, &args).unwrap();
    assert_eq!(preview["validCount"], 1, "{preview}");
    assert!(open().payload().hosts.is_empty());
    let key = "/tmp/agent.key";
    assert!(vault.load_default_key_passphrase(key).unwrap().is_none());
    args["dryRun"] = false.into();
    let added = vault.edit_agent_host(create, &args).unwrap();
    assert!(!added.to_string().contains("fixture"));
    let id = added["previewHosts"][0]["id"].as_str().unwrap();
    let slot = format!("host:password:{id}");
    let mut peer = open();
    args["hosts"][0]["passphrase"] = "fixture-C".into();
    let skipped = peer.edit_agent_host(create, &args).unwrap();
    assert_eq!(skipped["skippedExistingCount"], 1);
    assert_eq!(
        peer.load_default_key_passphrase(key).unwrap().as_deref(),
        Some("fixture-B")
    );
    assert!(!std::fs::read_to_string(root.path().join("vault.json"))
        .unwrap()
        .contains("fixture"));
    peer.edit_agent_host(update, &json!({"hostId":id,"label":"new"}))
        .unwrap();
    assert_eq!(
        peer.load_secret(&slot).unwrap().as_deref(),
        Some("fixture-A")
    );
    let clear = vault
        .edit_agent_host(
            update,
            &json!({"hostId":id,"password":"","keyPath":"","passphrase":""}),
        )
        .unwrap();
    assert_eq!(clear["host"]["label"], "new", "{clear}");
    assert!(peer.load_secret(&slot).unwrap().is_none());
    assert!(peer.load_default_key_passphrase(key).unwrap().is_none());
    vault
        .edit_agent_host(
            update,
            &json!({"hostId":id,"savePassword":true,"password":"fixture-D"}),
        )
        .unwrap();
    assert_eq!(
        peer.load_secret(&slot).unwrap().as_deref(),
        Some("fixture-D")
    );
    peer.edit_agent_host("vault_hosts_delete", &json!({"hostId":id}))
        .unwrap();
    assert!(open().payload().hosts.is_empty());
    assert!(vault.load_secret(&slot).unwrap().is_none());
}

#[derive(Default)]
struct RejectPassword(MemorySecretStore);
impl SecretStore for RejectPassword {
    fn get_secret(&self, k: &str) -> Result<Option<String>, DomainError> {
        self.0.get_secret(k)
    }
    fn set_secret(&self, k: &str, v: &str) -> Result<(), DomainError> {
        if v == "reject" {
            return Err(DomainError::SecretStore("refused".into()));
        }
        self.0.set_secret(k, v)
    }
    fn delete_secret(&self, k: &str) -> Result<(), DomainError> {
        self.0.delete_secret(k)
    }
}
#[test]
fn catty_hosts_rejected_keychain_write_rolls_back_other_rows_and_passphrases() {
    let root = tempfile::tempdir().unwrap();
    let store = FileVaultStore::with_dir(root.path().to_owned());
    let secrets = Arc::new(RejectPassword::default());
    let mut vault = VaultRuntime::open_with_store(store.clone(), secrets).unwrap();
    let path = "/tmp/fixture";
    vault.save_default_key_passphrase(path, "previous").unwrap();
    let args = json!({"hosts":[{"hostname":"one","keyPath":path,"passphrase":"next","password":"first"},{"hostname":"two","password":"reject"}]});
    assert!(vault.edit_agent_host("vault_hosts_create", &args).is_err());
    assert!(store.load_snapshot().unwrap().payload.hosts.is_empty());
    assert_eq!(
        vault.load_default_key_passphrase(path).unwrap().as_deref(),
        Some("previous")
    );
}
