//! A probe, a login screen or a successful local input enqueue cannot satisfy this test.
use netcatty_transport::{
    remote_desktop::{
        DesktopRoute, RdpSession,
        probe::{ProbeProtocol, probe},
    },
    traits::RemoteDesktopSession,
    types::{RdpConfig, RdpSecurityMode, RemoteDesktopEvent},
};
use std::{env, time::Duration};
use tokio::time::{sleep, timeout};

#[tokio::test]
#[ignore = "requires a fresh isolated scripts/test-lab/rdp/echo.py desktop"]
async fn rdp_desktop_echo() {
    let (security, label) = match env::var("NETCATTY_RDP_TEST_MODE").unwrap().as_str() {
        "rdp" => (RdpSecurityMode::StandardRdp, "Standard RDP · RC4-128"),
        "tls" => (RdpSecurityMode::Tls, "TLS"),
        "nla" => (RdpSecurityMode::Nla, "TLS / NLA"),
        _ => panic!("expected rdp, tls or nla"),
    };
    let cfg = RdpConfig {
        hostname: "127.0.0.1".into(),
        port: 3389,
        username: "lab".into(),
        password: Some(env::var("NETCATTY_RDP_TEST_PASSWORD").unwrap()),
        security,
        width: 800,
        height: 600,
        ..Default::default()
    };
    let (tx, _rx) = async_channel::unbounded();
    let report = probe(
        DesktopRoute::Direct,
        None,
        &cfg.hostname,
        cfg.port,
        ProbeProtocol::Rdp {
            security,
            load_balance_info: None,
        },
        tx,
    )
    .await
    .unwrap();
    eprintln!("probe only: {}", report.banner);
    let colors = [[32u8, 48, 96], [32, 128, 64], [160, 64, 96]];
    for (round, key) in [0x1e, 0x30].into_iter().enumerate() {
        let (tx, rx) = async_channel::unbounded();
        let login = RdpSession::connect_with_handshake_events(cfg.clone(), tx);
        tokio::pin!(login);
        let mut verified = false;
        let session = timeout(Duration::from_secs(25), async {
            loop {
                tokio::select! {
                    result = &mut login => break result.unwrap(),
                    Ok(event) = rx.recv() => if let RemoteDesktopEvent::CertificatePrompt {fingerprint_sha256, respond, ..} = event {
                        assert_ne!(security, RdpSecurityMode::StandardRdp);
                        assert_eq!(fingerprint_sha256, env::var("NETCATTY_RDP_TEST_SHA256").unwrap());
                        respond.send(true).await.unwrap();
                        verified = true;
                    }
                }
            }
        }).await.expect("activation");
        assert_eq!(session.security_label(), Some(label));
        assert_eq!(verified, security != RdpSecurityMode::StandardRdp);
        let events = session.events();
        for (step, color) in colors[round..=round + 1].iter().enumerate() {
            if step == 1 {
                for buttons in [0, 1, 0] {
                    session.send_pointer(91, 113, buttons, 0).await.unwrap();
                }
                for down in [true, false] {
                    session.send_key(key, down, None).await.unwrap();
                }
            }
            timeout(Duration::from_secs(15), async {
                loop {
                    match events.recv().await.unwrap() {
                        RemoteDesktopEvent::Error(e) => panic!("{e}"),
                        RemoteDesktopEvent::Frame(f)
                            if f.pixels
                                .chunks_exact(4)
                                .filter(|p| p.iter().zip(color).all(|(a, b)| a.abs_diff(*b) <= 6))
                                .take(128)
                                .count()
                                == 128 =>
                        {
                            break;
                        }
                        _ => {}
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("round {round}, missing {color:?}"));
            eprintln!("{label} round {round} received {color:?}");
        }
        session.close().await.unwrap();
        drop(session);
        sleep(Duration::from_secs(1)).await;
    }
}
