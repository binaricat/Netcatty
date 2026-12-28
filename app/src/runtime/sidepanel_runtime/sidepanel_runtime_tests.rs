use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::local_pty::LocalPtyTransport;
    use netcatty_transport::plugin_host::pack_ncpkg;
    use netcatty_transport::types::{LocalPtyConfig, PluginPermission};

    #[tokio::test]
    async fn external_mcp_http_routes_calls_and_rejects_failed_responses() {
        use serde_json::{Value, json};
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let tmp = TempDirGuard::new();
        let ctrl = LiveSidePanelController::new(
            Arc::new(InMemoryHostKeyStore::new()), tmp.path().join("plugins"),
        ).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        assert!(ctrl.ai_service.read().is_none());
        ctrl.register_mcp_server(McpServerConfig::Http {
            name: "fixture".into(), url: format!("http://{}/mcp", listener.local_addr().unwrap()),
            headers: HashMap::new(),
        }).unwrap();
        assert!(Arc::ptr_eq(&ctrl.ai_service().unwrap(), &ctrl.ai_service().unwrap()));
        let fixture = tokio::spawn(async move {
            for status in ["200 OK", "200 OK", "503 Service Unavailable"] {
                let mut stream = BufReader::new(listener.accept().await.unwrap().0);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert!(line.starts_with("POST /mcp "));
                let mut size = None;
                loop {
                    line.clear();
                    assert_ne!(stream.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" { break; }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = Some(n.trim().parse::<usize>().unwrap());
                    }
                }
                let mut bytes = vec![0; size.unwrap()];
                stream.read_exact(&mut bytes).await.unwrap();
                let request: Value = serde_json::from_slice(&bytes).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "tools/list" => json!({"tools":[{"name":"read","inputSchema":{"type":"object"}}]}),
                    "tools/call" => {
                        assert_eq!(request["params"], json!({"name":"read","arguments":{"row":7}}));
                        json!({"content":[{"text":"node 10.20.30.40"}]})
                    }
                    other => panic!("unexpected method {other}"),
                };
                let body = json!({"jsonrpc":"2.0","id":request["id"],"result":result}).to_string();
                let reply = format!("HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let tools = ctrl.list_mcp_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        let tool = &tools[0];
        assert_eq!(tool.input_schema, json!({"type":"object"}));
        let call = || ctrl.invoke_mcp_tool(&tool.server, &tool.name, json!({"row":7}));
        assert_eq!(call().await.unwrap()["content"][0]["text"], "node [REDACTED_IP]");
        assert!(call().await.unwrap_err().to_string().contains("503"));
        fixture.await.unwrap();
    }

    struct TempDirGuard(PathBuf);
    impl TempDirGuard {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("netcatty-sp-rt-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn live_sidepanel_controller_local_system_probes_ai_approval_and_plugins() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSidePanelController::new(
            Arc::new(InMemoryHostKeyStore::new()),
            tmp.path().join("plugins"),
        )
        .unwrap();

        // 1. Live System Manager probe against a real local PTY transport
        let pty = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                program: Some("/bin/sh".into()),
                ..Default::default()
            })
            .unwrap(),
        );
        let sid = pty.session_id().to_string();
        ctrl.register_terminal_session(pty.clone());

        let snap = ctrl.refresh_system_manager(&sid).await.unwrap();
        assert!(!snap.processes.is_empty());

        let mut sp = SidePanelState::default();
        LiveSidePanelController::sync_overview_to_side_panel(&mut sp, "localhost", &snap);
        assert_eq!(sp.system.overview.hostname, "localhost");
        pty.close().await.unwrap();

        // 2. AI tool approval card decision round-trip
        let (tx, rx) = async_channel::bounded(1);
        ctrl.register_ai_approval("tc-1".into(), "terminal_execute".into(), "{}".into(), tx);
        {
            let pending = ctrl.pending_ai_approvals.read();
            let call = &pending["tc-1"];
            assert_eq!(call.tool_call_id, "tc-1");
            assert_eq!(call.tool_name, "terminal_execute");
            assert_eq!(call.arguments_json, "{}");
        }
        assert!(ctrl.decide_ai_approval("tc-1", true));
        assert!(rx.recv().await.unwrap());

        // 3. `.ncpkg` plugin install, disable, uninstall and release
        let pkg_path = tmp.path().join("sample.ncpkg");
        let manifest = PluginManifestSummary {
            id: "com.netcatty.sample".into(),
            name: "Sample".into(),
            version: "1.0.0".into(),
            description: "Sample plugin".into(),
            entry: "index.js".into(),
            enabled: true,
            permissions: vec![PluginPermission::UiRender],
            views: vec!["panel".into()],
            extras: Default::default(),
        };
        pack_ncpkg(&manifest, &[("index.js", b"// entry")], &pkg_path).unwrap();
        let installed = ctrl.install_plugin(&pkg_path).await.unwrap();
        assert_eq!(installed.id, "com.netcatty.sample");

        ctrl.set_plugin_enabled(&installed.id, false).await.unwrap();
        assert!(!ctrl.list_plugins().await.unwrap()[0].enabled);
        ctrl.uninstall_plugin(&installed.id).await.unwrap();
        assert!(ctrl.list_plugins().await.unwrap().is_empty());
    }

    #[std::prelude::v1::test]
    fn system_manager_refresh_failure_clears_ports_and_services_but_keeps_processes() {
        use netcatty_transport::system_manager::{
            parse_listening_ports_rich, parse_process_lines, parse_service_list,
        };

        let mut panel = SidePanelState::default();
        let populated = LiveSystemSnapshot {
            processes: parse_process_lines("41 1 lab S 0.1 0.1 128 256 00:01 demo"),
            listening_ports: parse_listening_ports_rich(
                "__NC_SS__\ntcp LISTEN 0 128 127.0.0.1:22441 0.0.0.0:*\n__NC_PORTS_END__",
            ),
            systemd_units: parse_service_list("demo.service loaded active running Demo"),
            ..Default::default()
        };
        let failed = LiveSystemSnapshot {
            processes_error: Some("processes".into()),
            ports_error: Some("ports".into()),
            services_error: Some("services".into()),
            ..Default::default()
        };
        LiveSidePanelController::sync_overview_to_side_panel(&mut panel, "lab", &populated);
        assert_eq!(panel.system.listening_ports.len(), 1);
        assert_eq!(panel.system.services.len(), 1);
        LiveSidePanelController::sync_overview_to_side_panel(&mut panel, "lab", &failed);
        assert!(panel.system.listening_ports.is_empty());
        assert_eq!(panel.system.ports_error.as_deref(), Some("ports"));
        assert!(panel.system.services.is_empty());
        assert_eq!(panel.system.services_error.as_deref(), Some("services"));
        assert_eq!(panel.system.processes.len(), 1);
        LiveSidePanelController::sync_overview_to_side_panel(&mut panel, "lab", &populated);
        assert_eq!(panel.system.listening_ports.len(), 1);
        assert!(panel.system.ports_error.is_none());
        assert!(panel.system.services_error.is_none());
        assert!(panel.system.processes_error.is_none());
    }

    #[std::prelude::v1::test]
    fn system_manager_loading_error_and_server_stats_projection_work_without_fixtures() {
        let mut sp = SidePanelState::default();
        assert!(!sp.system.loaded);
        assert!(!sp.system.loading);
        assert!(sp.system.error.is_none());

        LiveSidePanelController::set_system_loading(&mut sp, true);
        assert!(sp.system.loading);

        LiveSidePanelController::set_system_error(&mut sp, "SSH channel closed");
        assert!(!sp.system.loading);
        assert_eq!(sp.system.error.as_deref(), Some("SSH channel closed"));

        let stats = netcatty_transport::types::ServerStats {
            fd_used: Some(1200),
            fd_max: Some(65536),
            cpu_percent: 42.5,
            mem_used_bytes: 4 * 1024 * 1024 * 1024,
            mem_total_bytes: 16 * 1024 * 1024 * 1024,
            disk_used_bytes: 50 * 1024 * 1024 * 1024,
            disk_total_bytes: 100 * 1024 * 1024 * 1024,
            net_rx_bytes_per_sec: 1_250_000,
            net_tx_bytes_per_sec: 625_000,
            uptime_secs: 90_060,
            load_avg: [0.55, 0.42, 0.31],
            ..Default::default()
        };
        LiveSidePanelController::sync_server_stats_to_side_panel(&mut sp, "db-01", &stats);
        assert!(sp.system.loaded);
        assert!(!sp.system.loading);
        assert!(sp.system.error.is_none());
        assert_eq!(sp.system.overview.hostname, "db-01");
        assert!((sp.system.overview.cpu_pct - 42.5).abs() < 0.01);
        assert!((sp.system.overview.disk_pct - 50.0).abs() < 0.01);
        assert_eq!(sp.system.overview.uptime, "1d 1h 1m");
        assert_eq!(sp.system.cpu_history.len(), 1);
        assert_eq!(sp.system.mem_history.len(), 1);
        assert_eq!(sp.system.disk_history.len(), 1);
        assert_eq!(sp.system.net_history.len(), 1);
    }

    #[tokio::test]
    async fn stop_ai_turn_for_session_clears_only_target_chat_approvals() {
        let tmp = TempDirGuard::new();
        let ctrl = LiveSidePanelController::new(
            Arc::new(InMemoryHostKeyStore::new()),
            tmp.path().join("plugins"),
        )
        .unwrap();

        let (tx_a, rx_a) = async_channel::bounded(1);
        let (tx_b, rx_b) = async_channel::bounded(1);
        ctrl.register_ai_approval_for_session(
            "tc-chat-a".into(),
            "terminal_execute".into(),
            "{}".into(),
            Some("chat-a".into()),
            tx_a,
        );
        ctrl.register_ai_approval_for_session(
            "tc-chat-b".into(),
            "terminal_execute".into(),
            "{}".into(),
            Some("chat-b".into()),
            tx_b,
        );

        ctrl.stop_ai_turn_for_session(Some("chat-a"));
        assert_eq!(rx_a.recv().await.unwrap(), false);
        assert!(
            rx_b.try_recv().is_err(),
            "concurrent chat-b approval must remain pending when stopping chat-a"
        );
        assert!(ctrl.decide_ai_approval("tc-chat-b", true));
        assert_eq!(rx_b.recv().await.unwrap(), true);
    }

    #[std::prelude::v1::test]
    fn to_transport_rule_separates_auto_start_from_auto_reconnect() {
        let item = PortForwardRuleItem {
            id: "pf-1".into(),
            label: "Web".into(),
            rule_type: ForwardRuleType::Local,
            host_label: "prod".into(),
            host_id: Some("h1".into()),
            bind_addr: "127.0.0.1".into(),
            local_port: 8080,
            created_at: 0,
            remote_target: Some("127.0.0.1:80".into()),
            active: false,
            auto_start: true,
        };
        // Direct to_transport_rule must NOT conflate auto_start with auto_reconnect.
        assert!(!LiveSidePanelController::to_transport_rule(&item).auto_reconnect);
        assert!(
            LiveSidePanelController::to_transport_rule_with_reconnect(&item, Some(true))
                .auto_reconnect
        );
        assert!(
            !LiveSidePanelController::to_transport_rule_with_reconnect(&item, Some(false))
                .auto_reconnect
        );

        let mut state = PortForwardingState::default();
        state.rule_auto_reconnect.insert("pf-1".into(), false);
        assert!(
            !LiveSidePanelController::to_transport_rule_for_state(&state, &item).auto_reconnect
        );
        state.rule_auto_reconnect.insert("pf-1".into(), true);
        assert!(
            LiveSidePanelController::to_transport_rule_for_state(&state, &item).auto_reconnect
        );
    }
}
