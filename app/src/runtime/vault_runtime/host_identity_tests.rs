use super::*;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use netcatty_domain::models::HostAuthMethod;
use serde_json::json;
use std::io::Read;

// Mount a real shared desktop store in a child process so its singleton and
// profile directory cannot affect other tests. The sealed fixture is deliberately
// unreadable: switching to an identity must not need the old manual password.
fn with_desktop_fixture(name: &str, test: impl FnOnce(&mut VaultRuntime)) {
    const CHILD: &str = "NETCATTY_TEST_HOST_IDENTITY_ROOT";
    let Some(dir) = std::env::var_os(CHILD) else {
        let temp = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .arg(name)
            .env_clear()
            .env(CHILD, temp.path())
            .env("HOME", temp.path())
            .env("XDG_CONFIG_HOME", temp.path())
            .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    };
    let root = PathBuf::from(dir).join("netcatty");
    let folder = root.join("Local Storage/leveldb");
    fs::create_dir_all(&folder).unwrap();
    let options = rusty_leveldb::in_memory();
    let env = options.env.clone();
    let memory_path = Path::new("fixture");
    let mut db = rusty_leveldb::DB::open(memory_path, options).unwrap();
    let sealed = format!("enc:v1:{}", BASE64.encode(b"v11abcdefghijklmnop"));
    let hosts: Vec<_> = ["ssh", "telnet"]
        .into_iter()
        .flat_map(|protocol| {
            let sealed = &sealed;
            (0..3).map(move |i| {
                let mut row = json!({
                    "id": format!("{protocol}-{i}"), "label": "Manual login",
                    "hostname": "example.invalid", "protocol": protocol,
                    "username": "manual-user", "authMethod": "password",
                    "authPolicyVersion": 1, "savePassword": true,
                });
                if protocol == "ssh" {
                    row["password"] = sealed.clone().into();
                    if i == 1 {
                        row["telnetEnabled"] = true.into();
                        row["telnetUsername"] = "other-login".into();
                        row["telnetPassword"] = sealed.clone().into();
                    }
                } else {
                    row["telnetUsername"] = "manual-user".into();
                    row["telnetPassword"] = sealed.clone().into();
                }
                row
            })
        })
        .collect();
    let identities = json!([{
        "id": "identity", "label": "Keychain login", "username": "identity-user",
        "authMethod": "password", "password": sealed, "created": 1,
    }]);
    db.put(b"VERSION", b"1").unwrap();
    let mut size = 0;
    for (key, value) in [
        ("netcatty_hosts_v1", json!(hosts)),
        ("netcatty_identities_v1", identities),
    ] {
        let bytes = [&[1], value.to_string().as_bytes()].concat();
        size += 1 + key.len() + bytes.len();
        db.put(format!("_app://netcatty\0\x01{key}").as_bytes(), &bytes)
            .unwrap();
    }
    // Chromium's origin metadata tracks the byte count adjusted on each save.
    let mut metadata = vec![8, 1, 16];
    while size >= 128 {
        metadata.push((size as u8) | 128);
        size >>= 7;
    }
    metadata.push(size as u8);
    db.put(b"META:app://netcatty", &metadata).unwrap();
    db.close().unwrap();
    drop(db);
    for name in env.children(memory_path).unwrap() {
        let mut bytes = Vec::new();
        env.open_sequential_file(&memory_path.join(&name))
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        fs::write(folder.join(name), bytes).unwrap();
    }
    FileVaultStore::connect_installed_desktop().unwrap();
    let store = FileVaultStore::with_dir(root);
    let secrets = store.vault_secrets(Arc::new(MemorySecretStore::default()));
    let mut vault = VaultRuntime::open_with_store(store, secrets).unwrap();
    assert!(vault.shares_desktop());
    assert_eq!(vault.payload().hosts.len(), 6);
    assert_eq!(vault.payload().identities.len(), 1);
    test(&mut vault);
}

#[test]
fn shared_ssh_identity_switch_clears_sealed_manual_password() {
    with_desktop_fixture(
        "shared_ssh_identity_switch_clears_sealed_manual_password",
        |vault| {
            for (i, username) in ["manual-user", "identity-user", ""].into_iter().enumerate() {
                let id = format!("ssh-{i}");
                let slot = format!("host:password:{id}");
                let mut host = vault.find_domain_host(&id).unwrap().clone();
                assert!(host.password.is_none());
                assert_eq!(host.extras["gpuiHostPassword"], true);
                assert!(vault.load_secret(&slot).is_err());
                host.username = username.into();
                host.identity_id = Some("identity".into());
                if i == 1 {
                    let mut redirected = host.clone();
                    redirected.telnet_username = None;
                    assert!(matches!(vault.save_edited_host(redirected, None), Err(DomainError::Validation(_))));
                    let saved = vault.reopen().unwrap();
                    let previous = saved.find_domain_host(&id).unwrap();
                    assert_eq!(previous.extras["gpuiHostPassword"], true);
                    assert_eq!(previous.extras["gpuiTelnetPassword"], true);
                }
                // The shared editor's empty input is unchanged on save.
                vault.save_edited_host(host, None).unwrap();
                let saved = vault.reopen().unwrap();
                let host = saved.find_domain_host(&id).unwrap();
                assert_eq!(host.identity_id.as_deref(), Some("identity"));
                assert!(host.password.is_none());
                assert!(!host.extras.contains_key("gpuiHostPassword"));
                assert_eq!(saved.load_secret(&slot).unwrap(), None);
                if i == 1 {
                    assert_eq!(host.telnet_username.as_deref(), Some("other-login"));
                    assert_eq!(host.extras["gpuiTelnetPassword"], true);
                }

                // Returning to manual login cannot resurrect the discarded password.
                let mut host = host.clone();
                host.identity_id = Some(String::new());
                vault.save_edited_host(host, None).unwrap();
                assert!(!vault
                    .find_domain_host(&id)
                    .unwrap()
                    .extras
                    .contains_key("gpuiHostPassword"));
                assert_eq!(vault.load_secret(&slot).unwrap(), None);
            }
            assert!(vault.load_secret("identity:password:identity").is_err());
        },
    );
}

#[test]
fn shared_telnet_identity_switch_clears_sealed_manual_password() {
    with_desktop_fixture(
        "shared_telnet_identity_switch_clears_sealed_manual_password",
        |vault| {
            for (i, username) in ["manual-user", "identity-user", ""].into_iter().enumerate() {
                let id = format!("telnet-{i}");
                let slot = format!("host:telnet-password:{id}");
                let mut host = vault.find_domain_host(&id).unwrap().clone();
                assert!(host.telnet_password.is_none());
                assert_eq!(host.extras["gpuiTelnetPassword"], true);
                assert!(vault.load_secret(&slot).is_err());
                host.username = username.into();
                host.telnet_username = None;
                host.telnet_identity_id = Some("identity".into());
                vault.save_edited_host(host, None).unwrap();
                let saved = vault.reopen().unwrap();
                let host = saved.find_domain_host(&id).unwrap();
                assert_eq!(host.telnet_identity_id.as_deref(), Some("identity"));
                assert!(host.telnet_password.is_none());
                assert!(!host.extras.contains_key("gpuiTelnetPassword"));
                assert_eq!(saved.load_secret(&slot).unwrap(), None);

                let mut host = host.clone();
                host.telnet_identity_id = None;
                vault.save_edited_host(host, None).unwrap();
                assert!(!vault
                    .find_domain_host(&id)
                    .unwrap()
                    .extras
                    .contains_key("gpuiTelnetPassword"));
                assert_eq!(vault.load_secret(&slot).unwrap(), None);
            }
        },
    );
}

#[test]
fn shared_manual_password_redirect_guard_remains_enforced() {
    with_desktop_fixture(
        "shared_manual_password_redirect_guard_remains_enforced",
        |vault| {
            for (protocol, marker) in [
                ("ssh", "gpuiHostPassword"),
                ("telnet", "gpuiTelnetPassword"),
            ] {
                let original = vault
                    .find_domain_host(&format!("{protocol}-0"))
                    .unwrap()
                    .clone();
                for method in [
                    HostAuthMethod::Password,
                    HostAuthMethod::Key,
                    HostAuthMethod::Certificate,
                ] {
                    let mut host = original.clone();
                    host.auth_method = Some(method);
                    // Key/certificate choices still preserve an untouched manual slot.
                    vault.save_edited_host(host.clone(), None).unwrap();
                    for change_username in [false, true] {
                        let mut redirected = host.clone();
                        redirected.identity_id = Some(String::new());
                        if change_username {
                            redirected.username = "different-user".into();
                        } else {
                            redirected.hostname = "different.invalid".into();
                        }
                        let error = vault.save_edited_host(redirected, None).unwrap_err();
                        assert!(matches!(error, DomainError::Validation(ref message)
                        if message == "Clear or re-enter the saved password before changing its destination."));
                        let saved = vault.reopen().unwrap();
                        let saved = saved.find_domain_host(&original.id).unwrap();
                        assert_eq!(saved.hostname, original.hostname);
                        assert_eq!(saved.username, original.username);
                        assert_eq!(saved.extras[marker], true);
                    }
                }
            }
        },
    );
}
