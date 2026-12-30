use super::*;
#[tokio::test]
async fn codebuddy_token_is_bound_to_one_peer_and_never_in_the_wire() {
    let dir = fixture("first");
    let path = dir.path().join("peer").canonicalize().unwrap();
    let script = include_str!("peer.py").replace(
        "import time",
        r#"import time
assert sys.argv[1:] == ["--acp"]
assert os.getenv("CODEBUDDY_AUTH_TOKEN") == "fixture-token=a"
assert os.getenv("CODEBUDDY_INTERNET_ENVIRONMENT") == "ioa"
assert os.getenv("CURSOR_API_KEY") != "fixture-cursor"
"#,
    );
    fs::write(&path, script).unwrap();
    let options=CodebuddyOptions::local(&path,"ioa","# comment\nCODEBUDDY_INTERNET_ENVIRONMENT=internal\nCODEBUDDY_CODE_PATH=ignored\nPARTIAL\nCODEBUDDY_AUTH_TOKEN=z\nCODEBUDDY_AUTH_TOKEN = fixture-token=a").unwrap();
    let command = path.to_str().unwrap();
    let req = || {
        let mut req = request(dir.path(), "question first");
        req.command = command;
        req.args = &["--acp"];
        req.cursor_api_key = Some("fixture-cursor");
        req
    };
    let cancel = CancellationToken::new();
    for kind in [ExternalAgentKind::Cursor, ExternalAgentKind::Acp] {
        assert!(
            run_configured_acp_turn(kind, req(), Some(&options), &cancel, None, None, None)
                .await
                .is_err()
        );
    }
    assert!(!dir.path().join("pid").exists());
    assert!(options.bound_env(command, &["--acp", "--custom"]).is_err());
    assert!(options
        .bound_env(dir.path().to_str().unwrap(), &["--acp"])
        .is_err());
    let turn = run_configured_acp_turn(
        ExternalAgentKind::CodeBuddy,
        req(),
        Some(&options),
        &cancel,
        None,
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(turn.text, "one two first");
    assert!(!fs::read_to_string(dir.path().join("trace.jsonl"))
        .unwrap()
        .contains("fixture-token"));
    assert_reaped(dir.path());
}

#[test]
fn codebuddy_rejects_foreign_and_sdk_only_options() {
    let root = tempfile::tempdir().unwrap();
    for line in [
        "PATH=/tmp",
        "NODE_OPTIONS=x",
        "CODEBUDDY_API_KEY=unsupported",
        "CODEBUDDY_AUTH_TOKEN=foo\0bar",
        "BASH_ENV=test",
    ] {
        assert!(CodebuddyOptions::local(root.path(), "internal", line).is_err());
    }
    assert!(CodebuddyOptions::local(root.path(), "other", "").is_err());
}
