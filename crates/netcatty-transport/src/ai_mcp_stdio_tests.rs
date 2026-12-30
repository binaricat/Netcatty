use super::*;

#[tokio::test]
async fn stdio_allows_cleanup_after_reply_and_reaps_stalled_servers() {
    for mode in ["clean", "stall", "malformed", "eof"] {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let script = r#"
            echo $$ > "$1"
            read -r init || exit 1
            echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}}'
            read -r initialized || exit 1
            read -r request || exit 1
            printf '%s\n' "$request" > "$1.request"
            case "$2" in
                eof) exec 1>&-; exec sleep 30 ;;
                malformed) echo invalid; exec sleep 30 ;;
            esac
            echo '{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}'
            if read -r extra; then exit 2; fi
            if [ "$2" = stall ]; then exec sleep 30; fi
            sleep 0.05
            echo done > "$1.done"
        "#;
        let service = CattyAiService::new().unwrap();
        service.register_mcp_server(McpServerConfig::Stdio {
            name: "fixture".into(),
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                script.into(),
                "fixture".into(),
                pid.display().to_string(),
                mode.into(),
            ],
            env: HashMap::new(),
        });
        let result = tokio::time::timeout(Duration::from_secs(5), service.list_mcp_tools())
            .await
            .expect("stdio child stalled");
        if matches!(mode, "clean" | "stall") {
            assert!(result.unwrap().is_empty());
        } else {
            assert!(matches!(result, Err(TransportError::Protocol(_))));
        }
        assert_eq!(pid.with_extension("done").exists(), mode == "clean");
        let request = std::fs::read_to_string(pid.with_extension("request")).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&request).unwrap()["method"], "tools/list");
        let child = std::fs::read_to_string(pid).unwrap().trim().parse().unwrap();
        let child = rustix::process::Pid::from_raw(child).unwrap();
        assert_eq!(
            rustix::process::test_kill_process(child),
            Err(rustix::io::Errno::SRCH),
            "{mode}"
        );
    }
}

#[tokio::test]
#[ignore = "exercises the full 15-second stdio deadline"]
async fn stdio_reaps_silent_initializer() {
    let dir = tempfile::tempdir().unwrap();
    let pid = dir.path().join("pid");
    let service = CattyAiService::new().unwrap();
    service.register_mcp_server(McpServerConfig::Stdio {
        name: "silent".into(),
        command: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            r#"read -r init && echo $$ > "$1" && exec sleep 30"#.into(),
            "fixture".into(),
            pid.display().to_string(),
        ],
        env: HashMap::new(),
    });
    let result = tokio::time::timeout(Duration::from_secs(20), service.list_mcp_tools())
        .await
        .expect("initialization hung");
    assert!(matches!(result, Err(TransportError::Timeout(_))));
    let child = std::fs::read_to_string(pid).unwrap().trim().parse().unwrap();
    assert_eq!(
        rustix::process::test_kill_process(rustix::process::Pid::from_raw(child).unwrap()),
        Err(rustix::io::Errno::SRCH)
    );
}

#[tokio::test]
async fn stdio_negotiates_before_call_and_never_replays_a_failed_tool() {
    for mode in ["ok", "rejected", "unsupported", "wrong-id", "call-error"] {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("requests");
        let script = r#"
            read -r init || exit 1
            printf '%s\n' "$init" >> "$1"
            echo '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'
            echo '{"jsonrpc":"2.0","id":17,"error":{"code":-32603,"message":"unrelated"}}'
            case "$2" in
                rejected) echo '{"jsonrpc":"2.0","id":0,"error":{"code":-32603,"message":"denied"}}' ;;
                unsupported) echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":"2099-01-01","capabilities":{"tools":{}}}}' ;;
                *) echo '{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}}' ;;
            esac
            for phase in initialized call; do
                read -r line || exit 0
                printf '%s\n' "$line" >> "$1"
            done
            echo '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'
            echo '{"jsonrpc":"2.0","id":"1","result":{"text":"wrong type"}}'
            # An EOF-sensitive peer stops work if the client disconnects early.
            exec 3<&0
            (read -r extra <&3 && printf '%s\n' "$extra" >> "$1"; touch "$1.eof") >&- &
            watcher=$!
            sleep 0.2
            if [ -f "$1.eof" ]; then exit 3; fi
            case "$2" in
                wrong-id) exec 1>&- ;;
                call-error) echo '{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"failed"}}' ;;
                *) echo '{"jsonrpc":"2.0","id":1,"result":{"text":"matched"}}' ;;
            esac
            wait "$watcher"
        "#;
        let service = CattyAiService::new().unwrap();
        service.register_mcp_server(McpServerConfig::Stdio {
            name: "local".into(),
            command: "/bin/sh".into(),
            args: vec![
                "-c".into(), script.into(), "fixture".into(),
                log.display().to_string(), mode.into(),
            ],
            env: HashMap::new(),
        });
        let result = service.invoke_mcp_tool("local", "echo", json!({"n":7})).await;
        let requests: Vec<Value> = std::fs::read_to_string(&log).unwrap().lines()
            .map(|line| serde_json::from_str(line).unwrap()).collect();
        let initialized = !matches!(mode, "rejected" | "unsupported");
        assert_eq!(log.with_extension("eof").exists(), initialized, "{mode}");
        assert_eq!(requests.len(), if initialized { 3 } else { 1 }, "{mode}");
        assert_eq!(requests[0]["method"], "initialize");
        assert_eq!(requests[0]["params"]["protocolVersion"], "2025-11-25");
        if initialized {
            assert_eq!(requests[1], json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
            assert_eq!(requests[2], json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"echo","arguments":{"n":7}}}));
        }
        if mode == "ok" {
            assert_eq!(result.unwrap(), json!({"text":"matched"}));
        } else {
            assert!(matches!(result, Err(TransportError::Protocol(_))), "{mode}");
        }
    }
}
