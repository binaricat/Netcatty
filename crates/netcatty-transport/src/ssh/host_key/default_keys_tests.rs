use super::super::{plan_with_defaults, AuthStep, SshAuthMethod, SshConnectConfig};
use super::*;
use russh::keys::ssh_key::{private::Ed25519Keypair, LineEnding, PrivateKey};

#[test]
fn default_identities_filter_files_and_preserve_preference_before_prompting() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path();
    let key: PrivateKey = Ed25519Keypair::from_seed(&[11; 32]).into();
    let pem = key.to_openssh(LineEnding::LF).unwrap();
    for name in [
        "id_work-1",
        "id_ed25519",
        "id_custom",
        "id_rsa",
        "id_",
        "id_work.pem",
        "id with spaces",
        "id_ed25519.pub",
        "config",
    ] {
        fs::write(dir.join(name), pem.as_bytes()).unwrap();
    }
    fs::write(dir.join("id_notakey"), b"not a key").unwrap();
    fs::write(
        dir.join("id_public"),
        key.public_key().to_openssh().unwrap(),
    )
    .unwrap();
    fs::create_dir(dir.join("id_directory")).unwrap();
    fs::write(
        dir.join("id_ecdsa"),
        b"-----BEGIN ENCRYPTED PRIVATE KEY-----\n",
    )
    .unwrap();
    let keys = scan(dir);
    let names: Vec<_> = keys
        .iter()
        .map(|p| Path::new(p).file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["id_ed25519", "id_rsa", "id_custom", "id_work-1", "id_ecdsa"]
    );
    let cfg = SshConnectConfig {
        auth_method: SshAuthMethod::Auto,
        password: Some("fixture".into()),
        use_ssh_agent: false,
        ..Default::default()
    };
    let plan = plan_with_defaults(&cfg, || keys.clone());
    assert_eq!(plan[0], AuthStep::SavedPassword);
    assert_eq!(
        plan[1..=keys.len()],
        keys.into_iter()
            .map(AuthStep::DefaultDiskKey)
            .collect::<Vec<_>>()
    );
}

#[test]
fn default_identities_never_scan_in_explicit_or_restricted_modes() {
    for auth_method in [
        SshAuthMethod::Agent,
        SshAuthMethod::Certificate,
        SshAuthMethod::Key,
        SshAuthMethod::Password,
        SshAuthMethod::KeyboardInteractive,
        SshAuthMethod::Auto,
    ] {
        let cfg = SshConnectConfig {
            identities_only: auth_method == SshAuthMethod::Auto,
            auth_method,
            ..Default::default()
        };
        let plan = plan_with_defaults(&cfg, || panic!("unexpected default identity scan"));
        assert!(!plan
            .iter()
            .any(|s| matches!(s, AuthStep::DefaultDiskKey(_))));
    }
}

// Run in a child so changing HOME never redirects other tests or touches the user's keys.
#[cfg(unix)]
#[tokio::test]
async fn default_identities_custom_name_authenticates_to_loopback() {
    use crate::{
        ssh::{InMemoryHostKeyStore, SshClientConnection},
        types::HostKeyPolicy,
    };
    use russh::server;
    use std::{sync::Arc, time::Duration};
    const FIXTURE: &str = "NETCATTY_TEST_DEFAULT_IDENTITIES_HOME";
    let key: PrivateKey = Ed25519Keypair::from_seed(&[17; 32]).into();
    let Some(home) = std::env::var_os(FIXTURE) else {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join(".ssh");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("id_office-1"),
            key.to_openssh(LineEnding::LF).unwrap().as_bytes(),
        )
        .unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("default_identities_custom_name_authenticates_to_loopback")
            .env(FIXTURE, temp.path())
            .env("HOME", temp.path())
            .env_remove("SSH_AUTH_SOCK")
            .status()
            .unwrap();
        assert!(result.success());
        return;
    };
    assert_eq!(dirs::home_dir().unwrap(), Path::new(&home));
    struct Peer(russh::keys::ssh_key::PublicKey);
    impl server::Handler for Peer {
        type Error = russh::Error;
        async fn auth_publickey(
            &mut self,
            _: &str,
            key: server::VerifiedPublicKey<'_>,
        ) -> Result<server::Auth, Self::Error> {
            assert_eq!(key.public_key.key_data(), self.0.key_data());
            Ok(server::Auth::Accept)
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        username: "fixture".into(),
        use_ssh_agent: false,
        auth_method: SshAuthMethod::Auto,
        host_key_policy: HostKeyPolicy::AcceptAll,
        ..Default::default()
    };
    let peer = tokio::spawn(async move {
        let mut cfg = server::Config::default();
        cfg.keys.push(Ed25519Keypair::from_seed(&[18; 32]).into());
        let (stream, _) = listener.accept().await.unwrap();
        let session = server::run_stream(Arc::new(cfg), stream, Peer(key.public_key().clone()))
            .await
            .unwrap();
        let _ = session.await;
    });
    let (tx, _rx) = async_channel::unbounded();
    let conn = tokio::time::timeout(
        Duration::from_secs(8),
        SshClientConnection::connect(&config, Arc::new(InMemoryHostKeyStore::default()), tx),
    )
    .await
    .unwrap()
    .unwrap();
    conn.disconnect().await.unwrap();
    peer.abort();
}
