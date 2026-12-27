use super::{SettingsRuntime, gpui};
use crate::shell::NetcattyShell;
use netcatty_transport::{
    ai::CattyAiService, external_mcp_loopback::shared, traits::AiService, types::McpServerConfig,
};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::Duration,
};

pub(super) fn forward(s: &mut NetcattyShell, cx: &mut gpui::Context<NetcattyShell>, enabled: bool) {
    let vault = s.vault_runtime.as_mut().unwrap();
    let mut p = vault.payload().clone();
    let port = std::env::var("NC_SSH_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    p.hosts = vec![netcatty_domain::models::Host {
        id: "fixture".into(),
        label: "fixture".into(),
        hostname: "127.0.0.1".into(),
        port: Some(port),
        username: "fixture".into(),
        ..Default::default()
    }];
    // A new ID keeps the failed handshake's runtime state from masking a second launch.
    let id = if enabled { "auto" } else { "manual" };
    p.port_forwarding_rules = vec![
        serde_json::from_value(json!({
            "id": id, "hostId": "fixture", "type": "dynamic", "label": "fixture",
            "bindAddress": "127.0.0.1", "localPort": 16660, "createdAt": 1,
            "autoStart": enabled, "autoReconnect": false
        }))
        .unwrap(),
    ];
    vault.replace_payload(p).unwrap();
    s.vault_subpages.port_forwarding = vault.to_ui_subpages().port_forwarding;
    s.refresh_named_rows();
    s.refresh_forward_hosts();
    s.forward_autostart_pending = true;
    s.start_saved_forwards(cx);
    assert_eq!(s.forward_autostart_pending, crate::upgrade_pending());
    assert!(!s.vault_subpages.port_forwarding.live.contains_key("manual"));
}

pub(super) fn configure(peer: &mut SettingsRuntime, url: &str) {
    peer.update_local_ui("netcatty_ai_external_mcp_mode_v1", |mode: &mut String| {
        *mode = "persistent".into()
    })
    .unwrap();
    peer.update_settings(|p| {
        p.external_mcp_enabled = true;
        p.ai.extras
            .insert("toolIntegrationMode".into(), json!("mcp"));
        p.ai.extras.insert(
            "mcpServers".into(),
            json!([{"name":"fixture","transport":"http","url":url,"enabled":true}]),
        );
    })
    .unwrap();
    assert!(!shared().is_running());
}

pub(super) fn respond(mut reader: BufReader<&TcpStream>) {
    let mut len = None;
    for line in reader.by_ref().lines() {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
            len = Some(n.parse::<usize>().unwrap());
        }
    }
    let len = len.unwrap();
    assert!(len < 4096);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["method"],
        "tools/list"
    );
    let answer = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"fixture"}]}}"#;
    write!(reader.into_inner(),"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",answer.len()).unwrap();
}

pub(super) fn mcp(handle: &tokio::runtime::Handle, root: &std::path::Path, url: String) {
    let mut settings = SettingsRuntime::open_in_dir(root.into()).unwrap();
    let server = shared();
    assert!(!server.is_running());
    settings
        .restore_external_mcp(|s| s.start_external_mcp(handle))
        .unwrap();
    let addr = server.address().unwrap();
    assert!(addr.ip().is_loopback());
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
    write!(stream,"POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",server.bearer_token(),body.len()).unwrap();
    assert!(
        BufReader::new(stream)
            .lines()
            .next()
            .unwrap()
            .unwrap()
            .contains(" 200 ")
    );
    // Discovery is on demand. Exercise the HTTP transport without submitting a model turn.
    let svc = CattyAiService::new().unwrap();
    let item = &settings.settings().ai.extras["mcpServers"][0];
    assert_eq!(item["url"], url);
    assert_eq!(item["enabled"], true);
    svc.sync_mcp_servers(vec![McpServerConfig::Http {
        name: "fixture".into(),
        url,
        headers: Default::default(),
    }]);
    std::fs::write("demand", []).unwrap();
    assert_eq!(
        handle.block_on(svc.list_mcp_tools()).unwrap()[0].name,
        "fixture"
    );
    settings
        .update_settings(|p| {
            p.external_mcp_enabled = false;
            p.ai.extras.insert("mcpServers".into(), json!([]));
        })
        .unwrap();
    let mut saved = SettingsRuntime::open_in_dir(root.into()).unwrap();
    saved
        .restore_external_mcp(|_| panic!("disabled listener"))
        .unwrap();
    assert!(!server.is_running());
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Err(error) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
            break;
        }
        assert!(std::time::Instant::now() < deadline, "listener still bound");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(saved.settings().ai.extras["mcpServers"], json!([]));
    svc.sync_mcp_servers(vec![]);
    assert!(handle.block_on(svc.list_mcp_tools()).unwrap().is_empty());
    eprintln!("inbound initialize=200; disabled listener stopped; cleared registry empty");
}
