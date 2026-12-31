use super::*;
use crate::external_mcp_loopback::ExternalMcpLoopback;

#[test]
fn command_mapping_and_flags() {
    let args = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let mut exec = args("exec --session test --json --");
    exec.push("echo hello".into());
    let (tool, params, _) = parse(&exec).unwrap();
    assert_eq!(tool, "terminal_execute");
    assert_eq!(params, json!({"sessionId":"test","command":"echo hello"}));
    assert_eq!(
        parse(&args("vault host get --host-id prod")).unwrap().1,
        json!({"hostId":"prod"})
    );
    assert!(parse(&args("env --chat-session-id other")).is_err());
    assert!(parse(&args("unknown")).is_err());
    for name in catalog().values() {
        assert!(
            matches!(name.as_str(), "status" | "session" | "cancel" | "resume")
                || progressive::CORE_MCP_TOOL_NAMES.contains(&name.as_str())
                || progressive::TOOLSET_NAMES
                    .iter()
                    .any(|s| progressive::toolset_members(s)
                        .unwrap()
                        .contains(&name.as_str())),
            "{name}"
        );
    }
}

#[tokio::test]
async fn local_stdio_lifecycle_and_invalid_bearer() {
    crate::init_tls_crypto_provider();
    let server = ExternalMcpLoopback::new();
    let addr = server.start().await.unwrap();
    let mut invalid = Client::new(addr.port(), "invalid".into()).unwrap();
    assert!(
        invalid
            .execute("status", json!({}))
            .await
            .unwrap_err()
            .contains("401")
    );
    let mut client = Client::new(addr.port(), server.bearer_token()).unwrap();
    let mut output = Vec::new();
    let input = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
"#;
    client.stdio(&input[..], &mut output, &[]).await.unwrap();
    let replies = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(replies.len(), 2);
    assert!(
        replies[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "get_environment")
    );
    assert_eq!(server.active_session_count(), 1);
    client.close().await;
    assert_eq!(server.active_session_count(), 0);
    assert_eq!(
        client.execute("status", json!({})).await.unwrap()["connected"],
        true
    );
    client.close().await;
    server.stop();
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_profile_restores_loaded_toolsets_after_rotation() {
    crate::init_tls_crypto_provider();
    let server = ExternalMcpLoopback::new();
    let port = server.start().await.unwrap().port();
    let id = uuid::Uuid::new_v4();
    let handle = tokio::runtime::Handle::current();
    server.register_client_profile(id, &handle).unwrap();
    let mut client = Client::new(port, server.bearer_token()).unwrap();
    let (input, mut writer) = io::pipe().unwrap();
    let (output, sink) = io::pipe().unwrap();
    let bridge = tokio::task::spawn_blocking(move || {
        let args = ["--client-profile".into(), id.to_string()];
        handle.block_on(client.stdio(io::BufReader::new(input), sink, &args))
    });
    let mut replies = io::BufReader::new(output).lines();
    let mut rpc = |msg: Value| {
        writeln!(writer, "{msg}").unwrap();
        serde_json::from_str::<Value>(&replies.next().unwrap().unwrap()).unwrap()
    };
    assert!(rpc(json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))["result"].is_object());
    for (i, set) in ["sessions", "sessions", "unknown"].iter().enumerate() {
        let reply = rpc(json!({"jsonrpc":"2.0","id":i+2,"method":"tools/call",
            "params":{"name":"load_netcatty_tools","arguments":{"toolset":set}}}));
        assert_eq!(reply["result"]["isError"] == true, *set == "unknown");
    }
    server.rotate_token();
    let list = rpc(json!({"jsonrpc":"2.0","id":5,"method":"tools/list"}));
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "session_recover"));
    assert!(!tools.iter().any(|t| t["name"] == "terminal_execute_bulk"));
    drop(writer);
    bridge.await.unwrap().unwrap();
    server.stop();
}

#[test]
fn piped_notes_preserve_empty_and_multiline_values_and_reject_conflicts() {
    let read = |args: &str, input: &[u8]| {
        parse_with_input(
            &args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            input,
            false,
        )
    };
    assert_eq!(
        read("notes create --content-stdin", b"").unwrap().1["content"],
        ""
    );
    assert_eq!(
        read("notes update --content-stdin", b"\xef\xbb\xbf# x\nline\n")
            .unwrap()
            .1["content"],
        "# x\nline\n"
    );
    assert_eq!(
        read("notes import --documents-stdin", br#"[{"content":"test"}]"#)
            .unwrap()
            .1["documents"][0]["content"],
        "test"
    );
    for invalid in [
        "notes create",
        "notes import --content-stdin --documents-stdin",
        "notes import --content-stdin --attachment-index 0",
        "notes update --documents-stdin",
        "env --content-stdin",
        "notes import --content-stdin --content value",
        "notes import --documents-stdin",
    ] {
        assert!(read(invalid, b"{}").is_err(), "{invalid}");
    }
    assert!(read("notes import --content-stdin", &[0xff]).is_err());
    assert!(
        read(
            "notes import --content-stdin",
            "📝".repeat(256001).as_bytes()
        )
        .is_err()
    );
    assert!(
        read(
            "notes create --content-stdin",
            &vec![0; 4 * 1024 * 1024 + 1]
        )
        .is_err()
    );
}

#[test]
fn sftp_compatibility_flags_preserve_octal_modes_and_paths() {
    let read = |args: &str| {
        parse(
            &args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
        .unwrap()
        .1
    };
    assert_eq!(
        read("sftp chmod --session id --remote-path /file --mode 0640"),
        json!({"sessionId":"id","path":"/file","mode":"0640"})
    );
    assert_eq!(
        read("sftp rename --session id --old-remote-path a --new-remote-path b"),
        json!({"sessionId":"id","oldPath":"a","newPath":"b"})
    );
    let transfer = read("sftp download --session id --remote-path /file --local-path file");
    assert_eq!(transfer["remotePath"], "/file");
    assert!(std::path::Path::new(transfer["localPath"].as_str().unwrap()).is_absolute());
}

#[test]
fn scoped_cli_arguments_preserve_host_job_and_attachment_selectors() {
    let parse_line = |cmd: &str| {
        parse(
            &cmd.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        parse_line("vault host open --host-id host --new-tab --workspace-id current")
            .unwrap()
            .1,
        json!({"hostId":"host","newTab":true,"workspaceId":"current"})
    );
    assert_eq!(
        parse_line("job-poll --job job1 --offset 9").unwrap().1,
        json!({"jobId":"job1","offset":9})
    );
    assert_eq!(
        parse_line("notes import --attachment-index 0").unwrap().1,
        json!({"attachmentIndex":0})
    );
    assert_eq!(
        parse_line("attachment read --filename file --max-bytes 25")
            .unwrap()
            .1,
        json!({"filename":"file","maxBytes":25})
    );
    assert!(parse_line("notes import --attachment-index -1").is_err());
    assert!(parse_line("notes import --attachment-index 0 --content hi").is_err());
    assert!(parse_line("session --scope-session x --session y").is_err());
    assert_eq!(
        parse_line("env --scope-session x --scope-session y")
            .unwrap()
            .1,
        json!({"scopedSessionIds":["x","y"]})
    );
}

#[test]
fn cli_rejects_incomplete_file_and_shell_requests_before_connecting() {
    for args in [
        "sftp list --session s",
        "sftp read --remote-path /f",
        "sftp rename --session s --old-remote-path /x",
        "sftp write --session s --remote-path /x",
        "sftp chmod --session s --remote-path /x",
        "sftp upload --session s --remote-path /x",
        "sftp download --session s --local-path f",
        "sftp home",
        "exec --session s -- echo split",
        "job-start --session s -- printf split",
        "exec --session s --",
        "exec --session s",
        "job-stop",
        "job-poll",
    ] {
        assert!(
            parse(
                &args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            )
            .is_err(),
            "{args}"
        );
    }
}

#[test]
fn cli_preserves_streams_shell_quoting_and_json_flag_as_data() {
    let run = |args: &[&str], reply: Value| {
        let (name, fields, output) =
            parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        (fields, output.render(&name, reply))
    };
    let command = "printf '%s' 'a b'";
    let (params, out) = run(
        &["exec", "--session", "id", "--", command],
        json!({"stdout":"out\n\n","stderr":"bad\n","exitCode":1}),
    );
    assert_eq!(params["command"], command);
    assert_eq!(out, "out\n\n[stderr] bad\n[exit code: 1]\n");
    let write = [
        "sftp",
        "write",
        "--session",
        "s",
        "--remote-path",
        "/a b",
        "--content",
        "--json",
    ];
    let (params, out) = run(&write, json!({"ok":true}));
    assert_eq!(params["content"], "--json");
    assert_eq!(out, "Wrote /a b.\n");
    let mut empty = write;
    empty[7] = "";
    assert_eq!(run(&empty, json!({})).0["content"], "");
    for (input, expected) in [("", "\n"), ("中文", "中文\n"), ("abc\r\n\n", "abc\r\n\n")] {
        let (_, out) = run(
            &["sftp", "read", "--session", "id", "--remote-path", "/f"],
            json!({"content":input}),
        );
        assert_eq!(out, expected);
    }
    let (params, out) = run(
        &[
            "sftp",
            "download",
            "--session",
            "id",
            "--remote-path",
            "/f",
            "--local-path",
            "target file",
        ],
        json!({}),
    );
    assert!(std::path::Path::new(params["localPath"].as_str().unwrap()).is_absolute());
    assert_eq!(out, "Downloaded /f -> target file.\n");
}

#[test]
fn cli_adapts_local_tool_replies_without_dropping_existing_json_keys() {
    let render = |name: &str, v: Value| {
        serde_json::from_str::<Value>(&output::Output::Json.render(name, v)).unwrap()
    };
    let session = render("session", json!({"sessionId":"s"}));
    assert_eq!(session["sessionId"], session["host"]["sessionId"]);
    assert_eq!(session["ok"], true);
    let stat = render(
        "sftp_stat",
        json!({"ok":true,"kind":"directory","mode":"0755"}),
    );
    assert_eq!(stat["stat"]["type"], stat["kind"]);
    let home = render("sftp_home", json!({"ok":true,"path":"/home/me"}));
    assert_eq!(home["homeDir"], home["path"]);
    let list =
        json!({"entries":[{"name":"test","kind":"file","size":0,"modified":"now","mode":"0644"}]});
    assert_eq!(
        output::Output::Text.render("sftp_list", list.clone()),
        "Type\tName\tSize\tPermissions\tModified\nfile\ttest\t0 bytes\t0644\tnow\n"
    );
    let entries = render("sftp_list", list);
    assert_eq!(entries["entries"][0]["type"], "file");
    assert_eq!(entries["entries"][0]["lastModified"], "now");
    assert_eq!(entries["entries"][0]["permissions"], "0644");
}

#[test]
fn job_and_status_text_leave_structured_responses_intact() {
    let v = json!({"jobId":"j","sessionId":"s","exitCode":0,"startedAt":1234,"updatedAt":"2025-01-01T02:00:00+02:00","output":"abc\n\n","nextOffset":6});
    for name in ["terminal_start", "terminal_poll", "terminal_stop"] {
        assert_eq!(
            output::Output::Text.render(name, v.clone()),
            "Job: j\nSession: s\nStatus: unknown\nStarted: 1970-01-01T00:00:01.234Z\nUpdated: 2025-01-01T00:00:00.000Z\nExit Code: 0\n\nabc\n\n"
        );
        assert_eq!(
            serde_json::from_str::<Value>(&output::Output::Json.render(name, v.clone())).unwrap(),
            v
        );
    }
    let status = output::Output::Text.render(
        "status",
        json!({"commandTimeoutMs":0,"sessionCount":3,"discoveryFilePath":"path"}),
    );
    assert!(status.contains("Command Timeout (ms): 0\nMax Iterations: unknown\nSessions: 3\n"));
    assert!(status.contains("Active Executions: unknown\n"));
    assert!(status.ends_with("Discovery File: path\n"));
    for args in ["", " --offset -2", " --offset invalid", " --offset 003"] {
        let args = format!("job-poll --job j{args}");
        let params = parse(
            &args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
        .unwrap()
        .1;
        assert_eq!(params["offset"], if args.ends_with("003") { 3 } else { 0 });
    }
}

#[test]
fn sftp_uses_filename_encoding_and_never_forwards_the_poll_offset() {
    for offset in ["4", "invalid"] {
        let args =
            format!("sftp read --remote-path /中 --session s --offset {offset} --encoding GB18030");
        let params = parse(
            &args
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        )
        .unwrap()
        .1;
        assert_eq!(
            params,
            json!({"sessionId":"s","path":"/中","encoding":"GB18030"})
        );
    }
}

#[tokio::test]
async fn sftp_read_fails_if_privacy_cannot_process_content() {
    use crate::external_mcp_loopback::ExternalMcpToolDispatcher;
    use netcatty_domain::ai_privacy::AiPrivacyConfig;
    struct Files;
    #[async_trait::async_trait]
    impl ExternalMcpToolDispatcher for Files {
        async fn call_tool(&self, _: &str, name: &str, args: Value) -> Result<Value, String> {
            assert_eq!(name, "sftp_read_file");
            let content = match args["path"].as_str().unwrap() {
                "large" => "x".repeat(8 * 1024 * 1024 + 1),
                "literal" => "[REDACTED]".to_owned(),
                _ => "file fixture-9".to_owned(),
            };
            Ok(json!({"ok":true,"content":content}))
        }
    }
    let server = ExternalMcpLoopback::new();
    server.set_dispatcher(Some(std::sync::Arc::new(Files)));
    server.sync_privacy(AiPrivacyConfig {
        enabled: true,
        patterns: vec!["fixture-[0-9]+".into()],
        ..Default::default()
    });
    let addr = server.start().await.unwrap();
    let mut client = Client::new(addr.port(), server.bearer_token()).unwrap();
    for (path, expected) in [
        ("large", None),
        ("literal", Some("[REDACTED]")),
        ("match", Some("file [REDACTED]")),
    ] {
        let result = client.execute("sftp_read_file", json!({"path":path})).await;
        client.close().await;
        match expected {
            Some(content) => assert_eq!(result.unwrap()["content"], content),
            None => assert!(result.unwrap_err().contains("privacy policy")),
        }
    }
    server.stop();
}

#[test]
fn poll_offsets_match_number_and_slice_index_conversion() {
    for (raw, expected) in [
        (" 003 ", 3),
        ("1.9e2", 190),
        ("7.95", 7),
        ("0x10", 16),
        ("0b101", 5),
        ("0o11", 9),
        ("Infinity", 0),
        ("-5", 0),
        ("NaN", 0),
        ("1e999", 0),
    ] {
        assert_eq!(poll_offset(raw), expected, "{raw}");
    }
    for name in ["cancel", "resume"] {
        assert!(matches!(
            output::Output::new(name, &json!({}), true),
            output::Output::Json
        ));
    }
}
