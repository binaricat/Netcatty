use super::driver::*;
use netcatty_domain::cli_runtime::CodexIntegration;
use std::collections::BTreeMap;

#[::core::prelude::v1::test]
fn login_urls_reject_lookalikes_and_incomplete_or_remote_redirects() {
    for bad in [
        "http://auth.openai.com/device",
        "https://auth.openai.com.example.invalid/device",
        "https://a@auth.openai.com/device",
        "https://auth.openai.com:8443/device",
        "https://auth.openai.com/login?foo=bar",
        "https://127.0.0.1/device",
        "https://auth.openai.com/oauth/authorize?redirect_uri=https%3A%2F%2Fexample.invalid",
    ] {
        assert!(valid_url(bad).is_none());
    }
    assert!(first_url(b"https://auth.openai.com/oauth/authorize?state=part", false).is_none());
    let complete="https://auth.openai.com/oauth/authorize?state=partial&redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback";
    let text = format!("https://example.invalid/first\n\x1b[36m{complete}\x1b[0m\n");
    assert_eq!(first_url(text.as_bytes(), false).as_deref(), Some(complete));
}

#[cfg(unix)]
#[tokio::test]
async fn mock_status_prioritizes_chatgpt_and_checks_custom_config_without_returning_credentials() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cli with spaces");
    std::fs::write(
        &path,
        "#!/bin/sh\n[ \"$*\" = 'login status' ] || exit 9\ncat status >&2\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut cli = Client {
        path,
        extra: BTreeMap::new(),
    };
    let status = dir.path().join("status");
    std::fs::write(&status, "Logged in using an API key - fake-secret").unwrap();
    assert_eq!(cli.status().await.unwrap().state, CodexIntegration::ApiKey);
    let config = dir.path().join(".codex");
    std::fs::create_dir(&config).unwrap();
    let cfg =
        "model_provider='proxy'\n[model_providers.proxy]\nname='Example'\nenv_key='FIXTURE_KEY'\n";
    std::fs::write(config.join("config.toml"), cfg).unwrap();
    let res = cli.status().await.unwrap();
    assert_eq!(
        res.state,
        CodexIntegration::CustomConfig { incomplete: true }
    );
    let display = res.custom.unwrap();
    assert_eq!(display.provider, "Example");
    assert_eq!(display.missing.as_deref(), Some("FIXTURE_KEY"));
    cli.extra.insert("FIXTURE_KEY".into(), "fake-secret".into());
    assert_eq!(
        cli.status().await.unwrap().state,
        CodexIntegration::CustomConfig { incomplete: false }
    );
    cli.extra.clear();
    std::fs::write(
        config.join("config.toml"),
        format!("{cfg}api_key='fake-secret'\n"),
    )
    .unwrap();
    assert_eq!(
        cli.status().await.unwrap().state,
        CodexIntegration::CustomConfig { incomplete: false }
    );
    std::fs::write(&status, "Logged in using ChatGPT").unwrap();
    assert_eq!(cli.status().await.unwrap().state, CodexIntegration::ChatGpt);
    std::fs::write(&status, vec![b'x'; 65537]).unwrap();
    assert!(cli.status().await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn explicit_refresh_probes_only_chatgpt_and_distinguishes_expiry_from_outages() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("codex");
    let dir = home.path().join(".codex");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("auth.json"), "mock").unwrap();
    std::fs::write(
        &path,
        r#"#!/bin/sh
case "$*" in
"login status") cat "$HOME/status";;
"exec --json --skip-git-repo-check --sandbox read-only --ephemeral -c mcp_servers={} ping")
  test "$PWD" != "$HOME" || exit 7
  echo probe >> "$HOME/count"
  echo '401 Unauthorized' >&2
  cat "$HOME/event";;
*) touch "$HOME/unexpected";exit 9;;
esac"#,
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let cli = Client {
        path,
        extra: BTreeMap::new(),
    };
    let status = home.path().join("status");
    let event = home.path().join("event");
    let count = home.path().join("count");
    std::fs::write(&status, "Logged in using an API key").unwrap();
    assert_eq!(
        cli.validate(None).await.unwrap().0.state,
        CodexIntegration::ApiKey
    );
    std::fs::write(&status, "Logged in using ChatGPT").unwrap();
    assert_eq!(cli.status().await.unwrap().state, CodexIntegration::ChatGpt);
    assert!(!count.exists());
    std::fs::write(&event, r#"{"type":"turn.completed"}"#).unwrap();
    let (_, cached, failed) = cli.validate(None).await.unwrap();
    assert!(cached.is_some() && !failed);
    assert!(!cli.validate(cached).await.unwrap().2);
    assert_eq!(std::fs::read_to_string(&count).unwrap(), "probe\n");
    std::fs::write(dir.join("auth.json"), "different profile").unwrap();
    std::fs::write(
        &event,
        r#"{"type":"turn.failed","error":{"message":"429 quota"}}"#,
    )
    .unwrap();
    let (s, _, failed) = cli.validate(cached).await.unwrap();
    assert_eq!(s.state, CodexIntegration::ChatGpt);
    assert!(failed);
    std::fs::write(
        &event,
        r#"{"type":"item.completed","message":"invalid_token"}"#,
    )
    .unwrap();
    assert!(cli.validate(None).await.unwrap().2);
    std::fs::write(
        &event,
        r#"{"type":"turn.failed","error":{"code":"invalid_grant"}}"#,
    )
    .unwrap();
    assert_eq!(
        cli.validate(None).await.unwrap().0.state,
        CodexIntegration::NotLoggedIn
    );
    assert!(!home.path().join("unexpected").exists());
}
