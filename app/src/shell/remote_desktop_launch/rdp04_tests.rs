use super::*;
use crate::shell::ui_test_support::offline_window;
use netcatty_transport::remote_desktop::probe::{probe, ProbeProtocol};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[::core::prelude::v1::test]
fn rdp04_resolve_direct_desktop_proxy_inheritance() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    ui.update(|_, cx| shell.update(cx, |s, _| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        data.proxy_profiles = serde_json::from_value(json!([
            {"id":"global","label":"Default","createdAt":1,"config":{"type":"socks5","host":"global.proxy","port":1080}},
            {"id":"group","label":"Team","createdAt":1,"config":{"type":"socks5","host":"group.proxy","port":1081}},
            {"id":"host","label":"Override","createdAt":1,"config":{"type":"socks5","host":"host.proxy","port":1082,"username":"local","password":" mock "}}
        ])).unwrap();
        data.group_configs=serde_json::from_value(json!([{"path":"prod/win","proxyProfileId":"group"}])).unwrap();
        let base = Host {id:"h1".into(), hostname:"desktop.invalid".into(),..Default::default()};
        let grouped = Host {id:"h2".into(), group:Some("prod/win".into()),..base.clone()};
        let saved = Host {id:"h3".into(),proxy_profile_id:Some("host".into()),..grouped.clone()};
        let direct = Host {id:"h4".into(),direct_proxy:Some(true),..saved.clone()};
        data.hosts=vec![base,grouped,saved,direct];
        vault.replace_payload(data).unwrap();
        vault.set_default_proxy_profile_id(Some("global".into())).unwrap();
        assert!(vault.payload().proxy_profiles.iter().all(|p| p.config.password.is_none()));
        s.settings_runtime = None;
        let lookup = |id| s.direct_desktop_proxy("",id).unwrap();
        assert_eq!(lookup("h1").unwrap().host,"global.proxy");
        assert_eq!(lookup("h2").unwrap().host,"group.proxy");
        let relay=lookup("h3").unwrap();
        assert_eq!(relay.host,"host.proxy");
        assert!(relay.password.as_deref()==Some(" mock "));
        assert!(lookup("h4").is_none());
    }));
    app.quit();
}

#[::core::prelude::v1::test]
fn desktop_proxy_draft_takes_priority_and_identity_is_used_on_loopback() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(root.path());
    let (saved, direct, missing) = ui.update(|_, cx| shell.update(cx, |s,cx| {
        let vault = s.vault_runtime.as_mut().unwrap();
        let mut data = vault.payload().clone();
        let host=Host{id:"desktop".into(),hostname:"desktop.invalid".into(),group:Some("Team".into()),..Default::default()};
        data.hosts = vec![host.clone()];
        data.group_configs=serde_json::from_value(json!([{"path":"Team","proxyConfig":{"type":"http","host":"127.0.0.1","port":port,"identityId":"login"}}])).unwrap();
        data.identities=serde_json::from_value(json!([{"id":"login","username":" operator ","label":"Relay","authMethod":"password","password":" test ","created":1}])).unwrap();
        vault.replace_payload(data).unwrap();
        let entry=crate::runtime::vault_runtime::domain_host_to_ui(&host);
        let saved=s.desktop_route("saved",&entry,false,None,cx);
        let mut draft=host.clone();
        draft.direct_proxy=Some(true);
        s.transient_hosts.insert("draft".into(),draft);
        let (budget,direct)=s.file_route_with_probe("draft",&entry,false,false,None,Some(tokio_util::sync::CancellationToken::new()),cx);
        let mut invalid=host;
        invalid.proxy_config=Some(serde_json::from_value(json!({"type":"http","host":"127.0.0.1","port":port,"identityId":"removed"})).unwrap());
        s.transient_hosts.insert("draft".into(),invalid);
        let (_,missing)=s.file_route_with_probe("draft",&entry,false,false,None,Some(tokio_util::sync::CancellationToken::new()),cx);
        assert!(budget.is_zero());
        (saved,direct,missing)
    }));
    app.quit();
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async move {
                assert!(matches!(direct.await, Ok(DesktopRoute::Direct)));
                assert!(matches!(missing.await, Err(TransportError::Connect(_))));
                let route = saved.await.unwrap();
                assert!(
                    matches!(&route,DesktopRoute::Proxy(p) if p.host=="127.0.0.1" && p.port==port)
                );
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let server = tokio::spawn(async move {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut headers = Vec::new();
                    while !headers.ends_with(b"\r\n\r\n") {
                        assert!(headers.len() < 4096);
                        headers.push(socket.read_u8().await.unwrap());
                    }
                    use base64::Engine;
                    let token = base64::engine::general_purpose::STANDARD.encode("operator: test ");
                    let request = String::from_utf8(headers).unwrap();
                    assert!(request.starts_with("CONNECT desktop.invalid:5999 "));
                    assert!(request.contains(&format!("Proxy-Authorization: Basic {token}\r\n")));
                    socket
                        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\nRFB 003.008\n")
                        .await
                        .unwrap();
                    let mut banner = [0; 12];
                    socket.read_exact(&mut banner).await.unwrap();
                    assert_eq!(&banner, b"RFB 003.008\n");
                    socket.write_all(&[1, 2]).await.unwrap();
                });
                let report = probe(
                    route,
                    None,
                    "desktop.invalid",
                    5999,
                    ProbeProtocol::Vnc,
                    async_channel::unbounded().0,
                )
                .await
                .unwrap();
                assert_eq!(report.banner, "RFB 003.008");
                server.await.unwrap();
            })
    })
    .join()
    .unwrap();
}
