//! Run only via scripts/test-lab/scp-reuse.sh in a disposable network namespace.
use bytes::Bytes;
use netcatty_transport::{
    HostKeyPolicy, SshAuthMethod, SshConnectConfig,
    scp_protocol::FileProtocolPreference,
    sftp::{ActiveFileProtocol, SftpOpenOptions, open_sftp_or_scp},
    ssh::{
        InMemoryHostKeyStore, SshClientConnection,
        pool::{LeaseKind, ReuseKind, SshTransportPool},
    },
};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

#[tokio::test]
#[ignore = "requires isolated OpenSSH fixture"]
async fn scp_reuses_shell_after_two_writes() {
    assert_eq!(std::env::var("NETCATTY_SCP_LAB").as_deref(), Ok("isolated"));
    let cfg = SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port: 22222,
        username: "fixture".into(),
        auth_method: SshAuthMethod::Password,
        password: Some("fixture-only".into()),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptNew,
        ..Default::default()
    };
    let pool = SshTransportPool::new(30000, 4);
    let store = Arc::new(InMemoryHostKeyStore::new());
    let (tx, _events) = async_channel::unbounded();
    let dial = |kind, lease, name: &'static str| {
        SshClientConnection::connect_or_reuse_on_pool(
            &pool,
            &cfg,
            store.clone(),
            &[],
            tx.clone(),
            false,
            kind,
            lease,
            name,
            None,
        )
    };
    let (conn, shell_lease, id) = dial(ReuseKind::Shell, LeaseKind::Shell, "terminal")
        .await
        .unwrap();
    let mut terminal = conn.open_session_channel().await.unwrap();
    terminal.exec(true, &b"cat"[..]).await.unwrap();
    let (shared, lease, shared_id) = dial(ReuseKind::Channel, LeaseKind::Sftp, "files")
        .await
        .unwrap();
    assert!(Arc::ptr_eq(&conn, &shared) && id == shared_id);
    let (files, protocol) = open_sftp_or_scp(
        shared,
        SftpOpenOptions {
            protocol: FileProtocolPreference::Scp,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(protocol, ActiveFileProtocol::Scp);
    assert_eq!(pool.return_transport(&lease).remaining, 2);
    let dir = "/home/fixture/roundtrip";
    files.mkdir(dir).await.unwrap();
    for round in 1..=2 {
        let path = format!("{dir}/payload {round}.bin");
        let bytes = Bytes::from(
            (0..262403)
                .map(|i| (i * 37 + round) as u8)
                .collect::<Vec<_>>(),
        );
        let (sender, input) = async_channel::unbounded();
        sender.send(bytes.clone()).await.unwrap();
        drop(sender);
        let result = files
            .write_stream(&path, 0, input, CancellationToken::new())
            .await;
        eprintln!(
            "write={round} result={result:?} disconnected={}",
            conn.is_disconnected()
        );
        assert_eq!(result.unwrap(), bytes.len() as u64);
        assert_eq!(files.stat(&path).await.unwrap().size, bytes.len() as u64);
        let (output, chunks) = async_channel::unbounded();
        files
            .read_stream(&path, 0, output, CancellationToken::new())
            .await
            .unwrap();
        let mut back = Vec::new();
        while let Ok(chunk) = chunks.recv().await {
            back.extend_from_slice(&chunk);
        }
        assert!(back == bytes);
        let (check, check_lease, check_id) = dial(ReuseKind::Channel, LeaseKind::Sftp, "check")
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&conn, &check) && check_id == id);
        assert_eq!(pool.return_transport(&check_lease).remaining, 2);
        eprintln!("round={round} exact={} original_transport=true", back.len());
        files.delete(&path, false).await.unwrap();
    }
    files.delete(dir, false).await.unwrap();
    files.close().await.unwrap();
    terminal.data(&b"alive"[..]).await.unwrap();
    let mut echo = Vec::new();
    while echo.len() < 5 {
        match terminal.wait().await {
            Some(russh::ChannelMsg::Data { data }) => echo.extend_from_slice(&data),
            Some(russh::ChannelMsg::Success | russh::ChannelMsg::WindowAdjusted { .. }) => continue,
            other => panic!("unexpected shell response: {other:?}"),
        }
    }
    assert_eq!(echo, b"alive");
    terminal.close().await.unwrap();
    assert!(pool.return_transport(&shell_lease).idle);
    eprintln!("shell echo after SCP close OK; explicit client disconnect ByApplication");
    conn.disconnect().await.unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
}
