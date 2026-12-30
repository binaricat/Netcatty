use super::*;
use crate::types::ProxyKind;
use tokio::io::AsyncWriteExt;

fn profile(path: String) -> ProxyConfig {
    ProxyConfig {
        kind: ProxyKind::OpenVpn,
        host: path,
        port: 0,
        username: None,
        password: None,
        command: None,
    }
}

#[tokio::test]
async fn bad_profile_does_not_dial_directly_or_echo_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.ovpn");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = profile(path.display().to_string());
    for contents in [
        None,
        Some("not-a-profile PRIVATE-MATERIAL\0"),
        Some("not-a-profile PRIVATE-MATERIAL"),
    ] {
        if let Some(value) = contents {
            std::fs::write(&path, value).unwrap();
        }
        let result = connect(
            &proxy,
            "127.0.0.1",
            listener.local_addr().unwrap().port(),
            Duration::from_secs(2),
        )
        .await;
        let error = result.err().expect("invalid VPN must fail").to_string();
        assert!(!error.contains("PRIVATE-MATERIAL"));
        assert!(error.contains("OpenVPN"));
    }
    assert!(timeout(Duration::from_millis(50), listener.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn simultaneous_borrows_share_only_the_same_live_slot() {
    let id = tokio::runtime::Handle::current().id();
    let first = slot((id, [1; 32]));
    let weak = Arc::downgrade(&first);
    assert!(Arc::ptr_eq(&first, &slot((id, [1; 32]))));
    assert!(!Arc::ptr_eq(&first, &slot((id, [2; 32]))));
    drop(first);
    assert!(weak.upgrade().is_none());
}

#[test]
fn auth_failure_wakes_setup_and_redacts_core_details() {
    let (tx, mut rx) = oneshot::channel();
    let events = Events {
        engine: OnceLock::new(),
        ready: Mutex::new(Some(tx)),
        packets: mpsc::channel(1).0,
        closed: CancellationToken::new(),
    };
    events.event(CoreEvent {
        name: "AUTH_FAILED".into(),
        info: "secret".into(),
        error: true,
        fatal: true,
    });
    assert!(
        matches!(rx.try_recv(),Ok(Err(TransportError::Auth(ref msg))) if !msg.contains("secret"))
    );
    assert!(events.closed.is_cancelled());
}

#[tokio::test]
#[ignore = "requires scripts/test-openvpn-linux.sh"]
async fn openvpn_live_echo() {
    let proxy = profile(std::env::var("NETCATTY_TEST_OVPN").unwrap());
    let dial = |host| connect(&proxy, host, 20222, Duration::from_secs(12));
    let (mut one, mut two) = tokio::try_join!(dial("echo.vpn.test"), dial("10.83.0.1")).unwrap();
    async fn echo(s: &mut stream::Stream, value: u8) {
        let data = vec![value; 65536];
        let (mut reader, mut writer) = tokio::io::split(s);
        let mut reply = vec![0; data.len()];
        tokio::try_join!(writer.write_all(&data), reader.read_exact(&mut reply)).unwrap();
        assert!(reply == data);
    }
    timeout(Duration::from_secs(10), async {
        tokio::join!(echo(&mut one, 1), echo(&mut two, 2));
        drop(one);
        echo(&mut two, 3).await;
    })
    .await
    .unwrap();
}
