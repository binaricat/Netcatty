use bytes::Bytes;
use netcatty_transport::{
    local_pty::{EtTransport, MoshTransport},
    ssh::{InMemoryHostKeyStore, SshClientConnection},
    traits::TerminalTransport,
    types::*,
};
use std::{env, path::PathBuf, sync::Arc, time::Duration};

async fn endpoint(ssh: &SshConnectConfig) -> Arc<SshClientConnection> {
    let (events, _rx) = async_channel::unbounded();
    Arc::new(
        SshClientConnection::connect(ssh, Arc::new(InMemoryHostKeyStore::new()), events)
            .await
            .unwrap(),
    )
}
async fn prove_shell(transport: &dyn TerminalTransport) {
    let events = transport.events();
    transport
        .write(Bytes::from_static(
            b"printf 'desktop-shell-result-%s\\n' $((218+655))\r",
        ))
        .await
        .unwrap();
    let mut output = Vec::new();
    tokio::time::timeout(Duration::from_secs(12), async {
        while let Ok(e) = events.recv().await {
            match e {
                TransportEvent::Output(b) => {
                    output.extend_from_slice(&b);
                    if output
                        .windows(b"desktop-shell-result-873".len())
                        .any(|w| w == b"desktop-shell-result-873")
                    {
                        return;
                    }
                }
                TransportEvent::Error(e) => panic!("{e}"),
                TransportEvent::Exited(c) => panic!("early exit {c:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("remote shell did not evaluate typed arithmetic");
    let res = transport
        .exec_one_shot("printf companion-verified")
        .await
        .unwrap();
    assert_eq!(res.stdout, "companion-verified");
    transport.close().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable loopback OpenSSH with mosh-server, temporary user key and actual mosh-client"]
async fn mosh_remote_udp_shell_and_failed_handshake() {
    let key = PathBuf::from(env::var("NETCATTY_MOSH_TEST_KEY").unwrap());
    let ssh = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: env::var("NETCATTY_MOSH_TEST_SSH_PORT")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(24271),
        username: env::var("NETCATTY_MOSH_TEST_USER").unwrap(),
        auth_method: SshAuthMethod::Key,
        keys: vec![SshKeyMaterial {
            key_id: None,
            label: "isolated".into(),
            private_key_pem: None,
            private_key_path: Some(key),
            passphrase: None,
            certificate_openssh: None,
        }],
        host_key_policy: HostKeyPolicy::AcceptNew,
        use_ssh_agent: false,
        ..Default::default()
    };
    let conn = endpoint(&ssh).await;
    let cfg = MoshConfig {
        ssh: Some(Box::new(ssh.clone())),
        session_id: "mosh-live-recheck".into(),
        hostname: ssh.hostname.clone(),
        port: ssh.port,
        username: ssh.username.clone(),
        mosh_binary: env::var("NETCATTY_MOSH_TEST_CLIENT").ok(),
        mosh_server_path: Some(env::var("NETCATTY_MOSH_TEST_SERVER").unwrap()),
        ssh_identity_file: None,
        extra_args: env::var("NETCATTY_MOSH_TEST_UDP_PORT")
            .ok()
            .map(|p| vec!["-p".into(), p])
            .unwrap_or_default(),
        cols: 100,
        rows: 30,
    };
    let (tx, _rx) = async_channel::unbounded();
    let session = MoshTransport::connect(&cfg, conn.clone(), &tx)
        .await
        .unwrap();
    prove_shell(&session).await;
    let mut missing = cfg;
    missing.mosh_server_path = Some("/nonexistent/netcatty-test-server".into());
    assert!(matches!(
        MoshTransport::connect(&missing, conn, &tx).await,
        Err(TransportError::Connect(_))
    ));
}

#[tokio::test]
#[ignore = "requires disposable etserver + OpenSSH, test password and a matching et client"]
async fn et_remote_shell_and_refused_port() {
    let ssh = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: 24272,
        username: "roamingfixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some(env::var("NETCATTY_ET_TEST_PASSWORD").unwrap()),
        host_key_policy: HostKeyPolicy::AcceptNew,
        use_ssh_agent: false,
        ..Default::default()
    };
    let conn = endpoint(&ssh).await;
    let cfg = EtConfig {
        jump_et_port: None,
        ssh: Some(Box::new(ssh.clone())),
        session_id: "et-live-recheck".into(),
        hostname: ssh.hostname.clone(),
        et_port: 24273,
        ssh_port: Some(ssh.port),
        username: ssh.username.clone(),
        et_binary: Some(env::var("NETCATTY_ET_TEST_CLIENT").unwrap()),
        extra_args: vec![],
        cols: 100,
        rows: 30,
    };
    let (tx, _rx) = async_channel::unbounded();
    let session = EtTransport::connect(&cfg, &ssh, conn.clone(), &tx)
        .await
        .unwrap();
    prove_shell(&session).await;
    let mut missing = cfg;
    missing.et_port = 1;
    assert!(matches!(
        EtTransport::connect(&missing, &ssh, conn, &tx).await,
        Err(TransportError::Connect(_))
    ));
}

#[tokio::test]
#[ignore = "requires two isolated etservers and separate SSH credentials"]
async fn et_native_jump_for_private_destination() {
    let jump = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: 24272,
        username: "roamingfixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some(env::var("NETCATTY_ET_TEST_PASSWORD").unwrap()),
        host_key_policy: HostKeyPolicy::AcceptNew,
        use_ssh_agent: false,
        ..Default::default()
    };
    let ssh = SshConnectConfig {
        hostname: env::var("NETCATTY_ET_TARGET_HOST").unwrap(),
        port: 22,
        password: Some(env::var("NETCATTY_ET_TARGET_PASSWORD").unwrap()),
        jump_chain: vec![jump.clone()],
        ..jump
    };
    let conn = endpoint(&ssh).await;
    let cfg = EtConfig {
        jump_et_port: Some(24273),
        ssh: Some(Box::new(ssh.clone())),
        session_id: "et-live-jump".into(),
        hostname: ssh.hostname.clone(),
        et_port: 24273,
        ssh_port: Some(22),
        username: ssh.username.clone(),
        et_binary: Some(env::var("NETCATTY_ET_TEST_CLIENT").unwrap()),
        extra_args: vec![],
        cols: 80,
        rows: 24,
    };
    let (tx, _rx) = async_channel::unbounded();
    let session = EtTransport::connect(&cfg, &ssh, conn, &tx)
        .await
        .expect("ET native jump");
    prove_shell(&session).await;
}
