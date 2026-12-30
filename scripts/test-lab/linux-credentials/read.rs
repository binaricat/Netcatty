use netcatty_domain::{storage::ProfileSecrets, FileVaultStore, SecretStore, VaultStore};
use std::io::Read;

fn main() {
    assert_eq!(std::env::current_dir().unwrap().to_str(), Some("/home/lab"));
    let store = FileVaultStore::default_isolated().unwrap();
    assert!(store.root_dir() == std::path::Path::new("/home/lab/data/netcatty-gpui"));
    if std::env::args().nth(1).as_deref() == Some("--probe-target") {
        let slots = ProfileSecrets::current("lab");
        let mut value = String::new();
        std::io::stdin().read_to_string(&mut value).unwrap();
        assert!(!value.is_empty());
        if slots.set_secret("test", &value).is_err() {
            assert!(!store.root_dir().join("storage-key-id").exists());
            println!("target unavailable");
        } else {
            assert!(slots.get_secret("test").ok().flatten() == Some(value));
            println!("target available");
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--expect-protection-error") {
        let result = store.import_desktop_snapshot(Default::default, |_| false);
        assert!(matches!(result, Err(netcatty_domain::DomainError::SecretStore(_))));
        return;
    }
    let data = store.load_snapshot().ok().expect("native read").payload;
    let slots = ProfileSecrets::current("vault");
    let get = |name: &str| slots.get_secret(name).ok().flatten().expect("native slot");
    let host = data.hosts.iter().find(|h| h.id == "jump").unwrap();
    let key = &data.keys[0];
    let identity = &data.identities[0];
    let proxy = &data.proxy_profiles[0].config;
    let actual = [
        if host.extras.get("gpuiHostPassword").is_some_and(|v| v == true) {
            get("host:password:jump")
        } else {
            host.password.clone().expect("host password")
        },
        if key.extras.get("gpuiKeyPrivateKey").is_some_and(|v| v == true) {
            assert!(key.private_key.is_empty());
            get(&format!("key:{}:private-key", key.id))
        } else {
            key.private_key.clone()
        },
        key.passphrase.clone().unwrap_or_else(|| get("key:k:passphrase")),
        if identity.extras.get("gpuiIdentityPassword").is_some_and(|v| v == true) {
            get("identity:password:i")
        } else {
            identity.password.clone().expect("identity password")
        },
        match proxy.extras.get("gpuiPasswordRef").and_then(|v| v.as_str()) {
            Some(version) => get(&format!("proxy:p:password:{version}")),
            None => proxy.password.clone().expect("proxy password"),
        },
    ];
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let expected: Vec<_> = input.split('\0').collect();
    if std::env::args().nth(1).as_deref() == Some("--totp") {
        assert_eq!(expected.len(), actual.len() + 2);
        for (i, id) in ["target", "service"].iter().enumerate() {
            let host = data.hosts.iter().find(|h| h.id == *id).unwrap();
            let config = host.totp.as_ref().unwrap();
            if host.extras.get("gpuiHostTotpUri").is_some_and(|v| v == true) {
                assert!(config.uri.is_empty());
                assert!(get(&format!("host:totp-uri:{id}")) == expected[5 + i]);
            } else {
                assert!(config.uri == expected[5 + i]);
            }
            assert!(config.auto_submit == Some(i == 1));
            assert!(config.prompt_pattern.as_deref() == Some("^Token:$"));
        }
    } else {
        assert_eq!(expected.len(), actual.len());
    }
    for (index, value) in actual.iter().enumerate() {
        assert!(value == expected[index], "native mismatch at field {index}");
    }
}
