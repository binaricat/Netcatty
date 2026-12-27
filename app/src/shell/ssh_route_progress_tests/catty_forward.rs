use super::*;
use crate::chrome::vault::port_forwarding::{ForwardRuleType, PortForwardRuleItem};
use netcatty_transport::{ai::CattyAiService, types::AiStreamChunk};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

#[::core::prelude::v1::test]
#[ignore = "requires explicit live Ollama opt-in and dedicated key on stdin"]
fn live_catty_forward_echo_and_release() {
    assert_eq!(std::env::var("NETCATTY_LIVE_FORWARD").as_deref(), Ok("1"));
    let mut key = String::new();
    std::io::stdin().read_line(&mut key).unwrap();
    assert!(!key.trim().is_empty());
    let root = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
    let rt = ui.read(TokioRuntime::handle);
    let local = (Ipv4Addr::LOCALHOST, 0);
    let echo = rt.block_on(TcpListener::bind(local)).unwrap();
    let target = echo.local_addr().unwrap();
    let (relay, server) = rt.block_on(ssh(Peer {
        forward: Some(target), reject_login: false, ready: Arc::new(AtomicBool::new(true)),
    }));
    let listener = std::net::TcpListener::bind(local).unwrap();
    let addr = listener.local_addr().unwrap();
    let bridge = ui.update(|_, cx| shell.update(cx, |s, cx| {
        let host = Host {
            id: "relay".into(), label: "Relay".into(), hostname: relay.ip().to_string(),
            port: Some(relay.port()), username: "tester".into(), password: Some("route-fixture".into()),
            auth_method: Some(HostAuthMethod::Password), ..Default::default()
        };
        s.insert_host_in_group(crate::runtime::vault_runtime::domain_host_to_ui(&host), "");
        s.vault_runtime.as_mut().unwrap().upsert_host(host).unwrap();
        s.vault_subpages.port_forwarding.rules.push(PortForwardRuleItem {
            id: "labpf".into(), label: "Echo".into(), rule_type: ForwardRuleType::Local,
            host_label: "Relay".into(), host_id: Some("relay".into()), bind_addr: addr.ip().to_string(),
            local_port: addr.port(), remote_target: Some(target.to_string()), created_at: 0,
            active: false, auto_start: false,
        });
        s.vault_nav_section = VaultNavSection::PortForwarding;
        cx.notify();
        s.side_panel_state.ai.read_tools.clone().unwrap()
    }));
    drop(listener);
    let tools = bridge.offered_tools(None);
    let cancel = CancellationToken::new();
    let (exec, _) = bridge.executor(VAULT_TAB_ID.into(), "echo-chat".into(), cancel.clone(), vec![], None);
    let service = CattyAiService::new().unwrap();
    let mut pump = |task: &tokio::task::JoinHandle<_>| {
        let start = Instant::now();
        while !task.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(60));
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
            if ui.debug_bounds("sftp-host-key-save").is_some() {
                click(&mut ui, "sftp-host-key-save");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    for name in ["portforward_start", "portforward_stop"] {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        let request = serde_json::from_value(json!({
            "baseUrl":"https://ollama.com/v1", "provider":"open-ai-compatible",
            "model":"gpt-oss:20b", "apiKey":key.trim(), "permissionMode":"auto",
            "maxSteps":1, "maxTokens":512, "tools":[tool],
            "messages":[{"role":"user","content":format!("Call {name} exactly once with ruleId labpf for my isolated loopback test.")}]
        })).unwrap();
        let rx = rt.block_on(service.stream_chat_turn(request, cancel.clone(), Some(exec.clone()), None)).unwrap();
        let task = rt.spawn(async move {
            let mut id = None;
            let mut result = None;
            while let Ok(event) = rx.recv().await {
                match event {
                    AiStreamChunk::ToolCall { name: actual, id: call, .. } => {
                        assert!(actual == name && id.is_none());
                        id = Some(call);
                    }
                    AiStreamChunk::ToolResult { tool_call_id, output, is_error } => {
                        assert!(id.as_ref() == Some(&tool_call_id) && result.is_none());
                        assert!(!is_error, "forward failed: {name}");
                        result = Some(output);
                    }
                    AiStreamChunk::ToolApprovalRequired { .. } | AiStreamChunk::Error(_) | AiStreamChunk::MessageError(_) => panic!("unexpected live turn event"),
                    _ => {}
                }
            }
            Ok::<_, String>(result.expect("missing result"))
        });
        pump(&task);
        let output = rt.block_on(task).unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), json!({"ok":true,"ruleId":"labpf"}));
        let list = rt.spawn(exec("portforward_tunnels_list".into(), json!({})));
        pump(&list);
        let listing: Value = serde_json::from_str(&rt.block_on(list).unwrap().unwrap()).unwrap();
        let tunnels = listing["tunnels"].as_array().unwrap();
        if name == "portforward_start" {
            assert_eq!(tunnels.len(), 1);
            assert_eq!(tunnels[0]["ruleId"], "labpf");
            assert_eq!(tunnels[0]["status"], "active");
            let duplicate = rt.spawn(exec(name.into(), json!({"ruleId":"labpf"})));
            pump(&duplicate);
            assert!(rt.block_on(duplicate).unwrap().unwrap_err().contains("already running or stopping"));
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    let mut client = TcpStream::connect(addr).await.unwrap();
                    let (mut peer, _) = echo.accept().await.unwrap();
                    client.write_all(b"PF-42").await.unwrap();
                    let mut bytes = [0; 5];
                    peer.read_exact(&mut bytes).await.unwrap();
                    assert_eq!(&bytes, b"PF-42");
                    peer.write_all(&bytes).await.unwrap();
                    let mut received = [0; 5];
                    client.read_exact(&mut received).await.unwrap();
                    assert_eq!(received, bytes);
                }).await.unwrap();
            });
        } else {
            assert!(tunnels.iter().all(|t| t["status"] != "active"));
            assert_eq!(std::net::TcpStream::connect(addr).unwrap_err().kind(), std::io::ErrorKind::ConnectionRefused);
            std::net::TcpListener::bind(addr).unwrap();
        }
    }
    server.abort();
}
