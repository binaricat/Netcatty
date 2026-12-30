use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

async fn response(protocol: &'static str, reply: &'static [u8]) -> Value {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut conn, _) = socket.accept().await.unwrap();
        if protocol == "rdp" {
            conn.read_exact(&mut [0; 19]).await.unwrap();
        }
        conn.write_all(reply).await.unwrap();
    });
    let out = probe(
        "127.0.0.1".into(),
        port,
        protocol,
        1000,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(out["reachable"], true);
    assert_eq!(out["port"], port);
    assert_eq!(out["protocol"], protocol);
    assert!(out["rttMs"].is_number());
    out
}

#[tokio::test]
async fn rfb_requires_a_complete_version_line() {
    let partial = response("vnc", b"RFB 00").await;
    assert_eq!(partial["bannerVerified"], false);
    let malformed = response("vnc", b"RFB xxx.008\n").await;
    assert_eq!(malformed["bannerVerified"], false);
    let good = response("vnc", b"RFB 003.008\n").await;
    assert_eq!(good["bannerVerified"], true);
    assert_eq!(good["bannerDetail"], "RFB 3.8");
}

#[tokio::test]
async fn x224_requires_a_complete_confirmation() {
    let partial = response("rdp", &[3, 0, 0, 19, 14, 208]).await;
    assert_eq!(partial["bannerVerified"], false);
    let good = response(
        "rdp",
        &[3, 0, 0, 19, 14, 208, 0, 0, 0, 0, 0, 2, 0, 8, 0, 1, 0, 0, 0],
    )
    .await;
    assert_eq!(good["bannerVerified"], true);
    assert_eq!(good["bannerDetail"], "RDP (TLS)");
    let refusal = response(
        "rdp",
        &[3, 0, 0, 19, 14, 208, 0, 0, 0, 0, 0, 3, 0, 8, 0, 5, 0, 0, 0],
    )
    .await;
    assert_eq!(refusal["bannerVerified"], false);
    assert!(refusal["error"].is_string());
}

#[tokio::test]
async fn silent_connected_peer_is_reachable_but_unverified() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let out = probe(
        "127.0.0.1".into(),
        port,
        "vnc",
        100,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(out["reachable"], true);
    assert_eq!(out["bannerVerified"], false);
    assert!(out["error"].is_string());
    drop(socket);
    let down = probe(
        "127.0.0.1".into(),
        port,
        "vnc",
        500,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(down["reachable"], false);
    assert!(down["error"].is_string());
}

#[tokio::test]
async fn cancellation_during_banner_read_releases_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cancel = CancellationToken::new();
    let task = tokio::spawn(probe(
        "127.0.0.1".into(),
        listener.local_addr().unwrap().port(),
        "vnc",
        5000,
        cancel.clone(),
    ));
    let (mut client, _) = listener.accept().await.unwrap();
    cancel.cancel();
    assert_eq!(task.await.unwrap().unwrap_err(), "Cancelled");
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), client.read(&mut [0]))
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn ssh_banner_can_span_reads_without_including_following_lines() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        conn.write_all(b"SS").await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        conn.write_all(b"H-2.0-fixture\r\nextra\r\n").await.unwrap();
    });
    let out = probe(
        "127.0.0.1".into(),
        port,
        "ssh",
        1000,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(out["bannerVerified"], true);
    assert_eq!(out["bannerDetail"], "SSH-2.0-fixture");
}
