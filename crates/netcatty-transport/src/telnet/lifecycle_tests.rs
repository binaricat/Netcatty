use super::*;
use tokio::net::TcpListener;
use tokio::time::timeout;

async fn pair(listener: &TcpListener) -> (TelnetTransport, TcpStream) {
    let transport = TelnetTransport::connect(TelnetConfig {
        hostname: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        session_id: "same-tab".into(),
        line_delay_ms: 60_000,
        ..Default::default()
    })
    .await
    .unwrap();
    let (peer, _) = listener.accept().await.unwrap();
    assert!(matches!(
        transport.events().recv().await.unwrap(),
        TransportEvent::Status(SessionStatus::Connected)
    ));
    (transport, peer)
}

async fn expect_exit(t: &TelnetTransport) {
    let events = t.events();
    assert!(matches!(
        events.recv().await.unwrap(),
        TransportEvent::Exited(_)
    ));
    assert!(t.write("late".into()).await.is_err());
    assert!(t.write_file_transfer("late".into()).await.is_err());
    assert!(t.interrupt().await.is_err());
    assert!(t.resize(83, 27).await.is_err());
    assert!(matches!(
        events.recv().await.unwrap(),
        TransportEvent::Status(SessionStatus::Disconnected)
    ));
    assert!(t.write_classified("late".into()).await.is_err());
    t.close().await.unwrap();
    assert!(events.recv().await.is_err());
}

#[tokio::test]
async fn telnet_seals_writes_before_exit_on_fin_drop_and_concurrent_close() {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        for mode in ["fin", "drop", "close"] {
            let (t, mut peer) = pair(&listener).await;
            t.write("PRE".into()).await.unwrap();
            t.write_file_transfer(Bytes::from_static(b"\xff"))
                .await
                .unwrap();
            let mut data = [0; 5];
            peer.read_exact(&mut data).await.unwrap();
            assert_eq!(&data, b"PRE\xff\xff");
            if mode == "drop" {
                drop(peer);
                expect_exit(&t).await;
            } else {
                if mode == "fin" {
                    peer.shutdown().await.unwrap();
                } else {
                    tokio::try_join!(t.close(), t.close()).unwrap();
                }
                expect_exit(&t).await;
                assert_eq!(peer.read(&mut data).await.unwrap(), 0);
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn telnet_fin_interrupts_pacing_without_replaying_into_reconnect() {
    timeout(Duration::from_secs(5), async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let (old, mut peer) = pair(&listener).await;
        let (result, ()) = tokio::join!(old.write("one\ntwo".into()), async {
            let mut first = [0; 5];
            peer.read_exact(&mut first).await.unwrap();
            assert_eq!(&first, b"one\r\n");
            peer.shutdown().await.unwrap();
            expect_exit(&old).await;
            let (new, mut next) = pair(&listener).await;
            assert!(old.write("stale".into()).await.is_err());
            new.write("fresh".into()).await.unwrap();
            next.read_exact(&mut first).await.unwrap();
            assert_eq!(&first, b"fresh");
            assert_eq!(peer.read(&mut first).await.unwrap(), 0);
        });
        assert!(result.is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn telnet_fin_releases_blocked_transfer_and_full_queue() {
    timeout(Duration::from_secs(10), async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let (t, mut peer) = pair(&listener).await;
        let transfer = t.write_file_transfer(vec![42; 16 << 20].into());
        let (in_flight, ()) = tokio::join!(transfer, async {
            assert_eq!(peer.read_u8().await.unwrap(), 42);
            // Stop reading so the first transfer cannot finish. Ordinary writes
            // acknowledge queue admission only, even behind a blocked transfer.
            let queued = t.write_file_transfer("queued".into());
            let (receipt, ()) = tokio::join!(biased; queued, async {
                for _ in 1..t.cmd_tx.max_capacity() {
                    t.write("queued".into()).await.unwrap();
                }
                assert_eq!(t.cmd_tx.capacity(), 0);
                let (blocked, ()) = tokio::join!(biased; t.write("blocked".into()), async {
                    peer.shutdown().await.unwrap();
                    expect_exit(&t).await;
                });
                assert!(blocked.is_err());
            });
            assert!(receipt.is_err());
        });
        assert!(in_flight.is_err());
    })
    .await
    .unwrap();
}
