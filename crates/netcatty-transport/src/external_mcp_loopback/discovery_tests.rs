use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discovery_tracks_rotation_stop_restart_and_profile_ownership() {
    let first = ExternalMcpLoopback::new();
    let second = ExternalMcpLoopback::new();
    let id = Uuid::new_v4();
    let key = id.to_string();
    let handle = tokio::runtime::Handle::current();
    assert!(first.register_client_profile(id, &handle).is_err());
    let port = first.start().await.unwrap().port();
    second.start().await.unwrap();
    first.register_client_profile(id, &handle).unwrap();
    assert!(second.register_client_profile(id, &handle).is_err());
    assert!(resolve("../other").is_err());
    assert!(resolve(&Uuid::new_v4().to_string()).is_err());
    assert_eq!(resolve(&key).unwrap().0, port);
    assert!(resolve(&key).unwrap().1 == first.bearer_token());
    first.rotate_token();
    assert!(resolve(&key).unwrap().1 == first.bearer_token());
    first.stop();
    assert!(resolve(&key).is_err());
    second.register_client_profile(id, &handle).unwrap();
    assert!(resolve(&key).unwrap().1 == second.bearer_token());
    second.stop();
    assert!(resolve(&key).is_err());
    let _ = fs::remove_file(directory().join(key).with_extension("lock"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "NETCATTY_TEST_CLI must name the just-built GPUI executable"]
async fn discovery_process_reconnects_without_secrets_in_config() {
    use std::{io::Write, os::unix::process::ExitStatusExt, process::Stdio};
    let exe = std::env::var_os("NETCATTY_TEST_CLI").unwrap();
    let id = Uuid::new_v4();
    let root = tempfile::tempdir().unwrap();
    let connect = |mixed: bool| {
        let mut launch = std::process::Command::new(&exe);
        launch
            .env_clear()
            .env("HOME", root.path())
            .env("PATH", "/usr/bin:/bin")
            .args(["--mcp-stdio", "--client-profile", &id.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if mixed {
            launch.env("NETCATTY_MCP_PORT", "1");
        }
        let mut child = launch.spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{},\"clientInfo\":{\"name\":\"fixture\",\"version\":\"1\"}}}\n");
        child.wait_with_output().unwrap()
    };
    let handle = tokio::runtime::Handle::current();
    for generation in 1..=2 {
        let server = ExternalMcpLoopback::new();
        server.start().await.unwrap();
        server.register_client_profile(id, &handle).unwrap();
        for attempt in 1..=2 {
            let output = connect(false);
            if !output.status.success() {
                // Never include child output, arguments or credentials in failure reports.
                let diagnostic = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
                let categories = ["profile", "connect", "transport", "timeout", "initialize"]
                    .into_iter()
                    .filter(|word| diagnostic.contains(*word))
                    .collect::<Vec<_>>();
                panic!(
                    "discovery generation {generation}, attempt {attempt}: exit={:?}, signal={:?}, stderr categories={categories:?}",
                    output.status.code(),
                    output.status.signal()
                );
            }
            let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(value["id"], 1);
            assert!(value["result"]["serverInfo"].is_object());
            assert!(!value.to_string().contains(&server.bearer_token()));
            assert!(!String::from_utf8_lossy(&output.stderr).contains(&server.bearer_token()));
            assert_eq!(server.active_session_count(), 0);
            server.rotate_token();
        }
        assert!(!connect(true).status.success());
        server.stop();
        assert!(!connect(false).status.success());
    }
    let _ = fs::remove_file(directory().join(id.to_string()).with_extension("lock"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_start_publishes_one_listener_and_one_discovery_address() {
    let server = ExternalMcpLoopback::new();
    let handle = tokio::runtime::Handle::current();
    let gate = std::sync::Barrier::new(8);
    let addresses = std::thread::scope(|scope| {
        let callers = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    handle.block_on(server.start()).unwrap()
                })
            })
            .collect::<Vec<_>>();
        callers
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<std::collections::HashSet<_>>()
    });
    let id = Uuid::new_v4();
    server.register_client_profile(id, &handle).unwrap();
    let port = resolve(&id.to_string()).unwrap().0;
    let generation = *server.lifecycle.lock();
    server.stop();
    assert!(resolve(&id.to_string()).is_err());
    let restarted = server.start().await.unwrap();
    server.register_client_profile(id, &handle).unwrap();
    assert!(!server.stop_generation(Some(generation)));
    assert_eq!(resolve(&id.to_string()).unwrap().0, restarted.port());
    server.stop();
    let _ = fs::remove_file(directory().join(id.to_string()).with_extension("lock"));
    assert_eq!(
        addresses.len(),
        1,
        "concurrent starts published competing listeners"
    );
    assert_eq!(addresses.iter().next().unwrap().port(), port);
}
