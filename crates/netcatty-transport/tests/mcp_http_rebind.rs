//! Switch the user-configurable endpoint without disturbing the private launcher.
use netcatty_transport::external_mcp_loopback::{ExternalMcpLoopback, HttpPreferences};
use std::{io::ErrorKind, net::SocketAddr, time::Duration};
use tokio::net::{TcpListener, TcpStream};

async fn initialize(server: &ExternalMcpLoopback, address: SocketAddr) {
    let response = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(format!("http://{address}/mcp"))
        .bearer_auth(server.bearer_token())
        .header("Content-Type", "application/json")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.headers().contains_key("mcp-session-id"));
}

#[tokio::test]
#[ignore = "requires IPv4 and IPv6 loopback on the same port"]
async fn fixed_http_switches_address_on_the_same_port_and_rolls_back_conflicts() {
    // reqwest constructs its TLS backend even for loopback HTTP.
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .unwrap();
    let server = ExternalMcpLoopback::new();
    let private = server.start().await.unwrap();
    let reserved = TcpListener::bind("[::1]:0").await.unwrap();
    let v6 = reserved.local_addr().unwrap();
    let mut prefs = HttpPreferences {
        enabled: true,
        port: v6.port(),
        ..Default::default()
    };
    let v4 = prefs.address().unwrap();
    server.configure_http(&prefs).await.unwrap();
    initialize(&server, v4).await;

    prefs.allow_custom_bind = true;
    prefs.listen_address = "::1".into();
    assert_eq!(prefs.client_url().unwrap(), format!("http://{v6}/mcp"));
    let error = server.configure_http(&prefs).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AddrInUse);
    assert_eq!(server.http_address(), Some(v4));
    initialize(&server, v4).await;

    drop(reserved);
    for (custom, next, old) in [(true, v6, v4), (false, v4, v6)] {
        prefs.allow_custom_bind = custom;
        server.configure_http(&prefs).await.unwrap();
        assert_eq!(server.http_address(), Some(next));
        initialize(&server, next).await;
        assert!(TcpStream::connect(old).await.is_err());
        assert_eq!(server.address(), Some(private));
        initialize(&server, private).await;
    }
    server.stop();
}
