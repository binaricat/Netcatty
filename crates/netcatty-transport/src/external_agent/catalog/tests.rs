use super::*;

#[test]
fn catalog_does_not_present_log_messages_as_models() {
    use ExternalAgentKind::*;
    assert_eq!(parse(Grok, "Default model: grok-4.7\n* grok-4.7 (default)\n- grok-4.6\n"), ["grok-4.7","grok-4.6"]);
    assert_eq!(parse(OpenCode, "Loading...\nopencode-go/model-1\nopencode-go/model-1\n"), ["opencode-go/model-1"]);
    assert_eq!(parse(Agy, "Fetching models\nmodel-x\tModel X\n"), ["model-x"]);
    assert_eq!(parse(CodeBuddy, "--model <model> Currently supported: (hy4std, glm-5.4)"), ["hy4std","glm-5.4"]);
    assert!(parse(Grok, "not logged in").is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn catalog_probes_never_submit_a_prompt() {
    use std::os::unix::fs::PermissionsExt;
    use ExternalAgentKind::*;
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("fixture cli");
    for (kind, script, expected) in [
        (Grok, r#"test "$*" = "--no-auto-update models" && echo '* grok-4.7 (default)'"#, "grok-4.7"),
        (OpenCode, r#"test "$*" = models && echo 'provider/visible'"#, "provider/visible"),
        (ClaudeCode, r#"test "$ANTHROPIC_MODEL" = fixture || exit 1
case "$*" in *--settings*fixture*) ;; *) exit 1;; esac
read -r line
case "$line" in *initialize*) echo '{"type":"control_response","response":{"subtype":"success","request_id":"netcatty-models","response":{"models":[{"value":"opus"}]}}}';; esac"#, "opus"),
        (Copilot, r#"read -r header
printf 'Content-Length: 60\r\n\r\n%s' '{"jsonrpc":"2.0","id":1,"result":{"models":[{"id":"auto"}]}}'"#, "auto"),
    ] {
        std::fs::write(&cli, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
        let opts = super::super::ClaudeOptions::local(None, Some(r#"{"model":"fixture"}"#), "ANTHROPIC_MODEL=fixture").unwrap();
        assert_eq!(probe_agent_models(kind,cli.to_str().unwrap(),dir.path(), &opts).await.unwrap(), [expected]);
    }
}
