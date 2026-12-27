use super::*;

#[test]
fn telemetry_rates_use_actual_elapsed_time_and_smoothing() {
    let mut stats = Period::default();
    let mut c = Counters {
        rx: 3000,
        tx: 600,
        ..Default::default()
    };
    let first = stats.snapshot(&c, INTERVAL);
    assert_eq!((first.rx_bps, first.tx_bps), (2000., 400.));
    c.rx += 1000;
    let second = stats.snapshot(&c, Duration::from_secs(2));
    assert_eq!((second.rx_bps, second.tx_bps), (1100., 160.));
    assert_eq!((second.total_rx_bytes, second.total_tx_bytes), (4000, 600));
    assert!(second.rtt_ms.is_none());
}

#[tokio::test]
async fn telemetry_tunnel_counts_actual_partial_payload_and_drops_timer() {
    let (local, mut remote) = tokio::io::duplex(4);
    let (tx, rx) = async_channel::bounded(4);
    let mut io = wrap(
        local,
        &tx,
        None,
        Duration::from_millis(125),
        Security {
            tls: true,
            ssh_tunnel: true,
        },
        None,
    );
    drop(tx);
    assert!(
        matches!(rx.recv().await.unwrap(),RemoteDesktopEvent::NetworkStats(s) if s.tls && s.ssh_tunnel && s.rtt_ms==Some(125.))
    );
    assert_eq!(io.write(b"abcdef").await.unwrap(), 4);
    let mut buf = [0; 4];
    remote.read_exact(&mut buf).await.unwrap();
    remote.write_all(b"xyz").await.unwrap();
    io.read_exact(&mut buf[..3]).await.unwrap();
    let RemoteDesktopEvent::NetworkStats(s) =
        tokio::time::timeout(Duration::from_secs(4), rx.recv())
            .await
            .unwrap()
            .unwrap()
    else {
        panic!()
    };
    assert!(s.tls && s.ssh_tunnel);
    assert_eq!((s.total_tx_bytes, s.total_rx_bytes), (4, 3));
    assert!(s.rx_bps > 0. && s.tx_bps > 0.);
    assert!(s.rtt_ms.unwrap() < 125.);
    drop(io);
    assert!(tokio::time::timeout(Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .is_err());
}

#[tokio::test]
async fn telemetry_direct_connect_probe_targets_only_loopback_and_stops_on_drop() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, _rx) = async_channel::bounded(8);
    let (inner, _peer) = tokio::io::duplex(16);
    let io = wrap(
        inner,
        &tx,
        Some(("127.0.0.1".into(), port)),
        Duration::from_millis(90),
        Security::default(),
        None,
    );
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(7), listener.accept())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stream.read(&mut [0]).await.unwrap(), 0);
    tokio::task::yield_now().await;
    assert!(io.counters.lock().rtt.unwrap() < 90.);
    drop(io);
}

#[tokio::test]
async fn telemetry_vnc_fence_negotiates_matches_and_rejects_oversized_frames() {
    assert!(build_vnc_set_encodings(None, None).contains(&-312));
    let fence = Fence::default();
    let (tx, mut rx) = mpsc::unbounded_channel();
    assert!(fence.request().is_none());
    let counters = Arc::new(Mutex::new(Counters::default()));
    fence.0.lock().counter = Some(counters.clone());
    fence
        .receive(&mut &packet(0x80000003, b"echo")[1..], &tx)
        .await
        .unwrap();
    assert_eq!(rx.try_recv().unwrap(), packet(3, b"echo"));
    let request = fence.request().unwrap();
    assert_eq!(&request[9..13], b"NCFT");
    fence
        .receive(&mut &packet(0, b"NCFTxxxx")[1..], &tx)
        .await
        .unwrap();
    assert!(counters.lock().rtt.is_none());
    fence
        .receive(&mut &packet(0, &request[9..])[1..], &tx)
        .await
        .unwrap();
    assert!(counters.lock().rtt.is_some());
    assert!(fence.0.lock().pending.is_empty());
    assert!(fence
        .receive(&mut &packet(0, &[0; 65])[1..], &tx)
        .await
        .is_err());
}
