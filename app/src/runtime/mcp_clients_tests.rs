use super::*;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use Client::*;
use Status::*;

#[cfg(target_os = "linux")]
#[test]
fn appimage_registration_survives_remount_without_redirecting_other_installs() {
    let tmp = tempfile::tempdir().unwrap();
    let image = tmp.path().join("Net Catty.AppImage");
    fs::write(&image, []).unwrap();
    for mount in [".mount_first", ".mount_next"] {
        let dir = tmp.path().join(mount);
        let exe = dir.join("usr/lib/netcatty/netcatty");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, []).unwrap();
        std::os::unix::fs::symlink("usr/lib/netcatty/netcatty", dir.join("AppRun")).unwrap();
        assert_eq!(client_executable(&exe, &dir, &image), image);
        let installed = Path::new("/usr/lib/netcatty/netcatty");
        assert_eq!(client_executable(installed, &dir, &image), installed);
    }
}

fn setup() -> Setup {
    Setup {
        executable: "/Test/Bob's \"Net Cat\" $(echo ignored); /app".into(),
        profile: uuid::Uuid::new_v4().to_string(),
    }
}
fn fake(dir: &Path, body: &str) -> PathBuf {
    let cli = dir.join("test CLI");
    fs::write(&cli, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    cli
}
fn entry(s: &Setup) -> Value {
    json!({"name":NAME,"transport":{"type":"stdio","command":s.executable,"args":s.args()}})
}

#[tokio::test]
async fn direct_argv_is_shell_safe_user_scoped_and_idempotent() {
    let s = setup();
    for (client, exe) in [(Codex, "codex"), (Claude, "claude"), (Grok, "grok")] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let probe = if client == Claude {
            "mcp get netcatty-external"
        } else {
            "mcp list --json"
        };
        let result = match client {
            Claude => format!(
                "Scope: User config\nCommand: {}\nArgs: {}\n",
                s.executable,
                s.args().join(" ")
            ),
            Grok => {
                json!({"mcpServers":{(NAME):{"command":s.executable,"args":s.args()}}}).to_string()
            }
            _ => json!([entry(&s)]).to_string(),
        };
        fs::write(dir.join("existing"), result).unwrap();
        let cli = fake(
            dir,
            r#"
test "$PWD" = "$HOME"
test -z "${CODEX_HOME-}${CLAUDE_CONFIG_DIR-}${GROK_HOME-}${NETCATTY_EXTERNAL_MCP_DISCOVERY_FILE-}"
case "$2" in
  list|get)
    printf '%s\n' "$*" >> probes
    if test -e installed; then cat existing
    elif test "$2" = get; then echo 'No MCP server found with name: "netcatty-external"' >&2; exit 1
    else echo '[]'; fi ;;
  add)
    printf '%s\n' "$@" >> added
    : > installed ;;
  *) exit 42 ;;
esac"#,
        );
        assert_eq!(s.check(client, &cli).await, Ready);
        let (a, b) = tokio::join!(s.add(client, &cli), s.add(client, &cli));
        assert_eq!((a, b), (Configured, Configured));
        let mut args = vec!["mcp", "add"];
        if client == Claude {
            args.extend(["-s", "user"]);
        }
        args.extend([
            NAME,
            "--",
            &s.executable,
            "--mcp-stdio",
            "--client-profile",
            &s.profile,
        ]);
        assert_eq!(
            fs::read_to_string(dir.join("added")).unwrap(),
            args.join("\n") + "\n"
        );
        assert_eq!(
            fs::read_to_string(dir.join("probes")).unwrap(),
            (probe.to_owned() + "\n").repeat(4)
        );
        args.insert(0, exe);
        assert_eq!(shell_words::split(&s.command(client)).unwrap(), args);
    }
}

#[tokio::test]
async fn never_modify_conflicting_or_unknown_entries() {
    let s = setup();
    let tmp = tempfile::tempdir().unwrap();
    let cli = fake(
        tmp.path(),
        r#"
if test "$2" != list; then : > mutation; exit 1; fi
cat listing"#,
    );
    for (output,status) in [
        ("".to_owned(),Error),("null".into(),Error),("{}".into(),Error),
        ("[{}]".into(),Error),("unrecognized output".into(),Error),
        (json!([entry(&s),entry(&s)]).to_string(),Conflict),
        (json!([{"name":NAME,"enabled":false}]).to_string(),Conflict),
        (json!([{"name":NAME,"transport":{"type":"http","url":"example.invalid"}}]).to_string(),Conflict),
        (json!([{"name":NAME,"transport":{"type":"stdio","command":s.executable,"args":["--mcp-stdio","--client-profile",uuid::Uuid::new_v4()]}}]).to_string(),Conflict),
    ]{
        fs::write(tmp.path().join("listing"),output).unwrap();
        assert_eq!(s.add(Codex,&cli).await,status);
        assert!(!tmp.path().join("mutation").exists());
    }
}

#[tokio::test]
async fn list_fallback_and_successful_but_ineffective_add() {
    let s = setup();
    let tmp = tempfile::tempdir().unwrap();
    let cli = fake(
        tmp.path(),
        r#"
if test "$2" = list; then
  if test "$#" = 3; then exit 2; fi
  echo "No MCP servers configured."
else
  test "$2" = add; : > added
fi"#,
    );
    assert_eq!(s.add(Grok, &cli).await, Error);
    assert!(tmp.path().join("added").exists());
    assert_eq!(s.check(Codex, &cli).await, Error);
    assert_eq!(s.check(Cursor, &cli).await, Missing);
    assert_eq!(s.check(Other, &cli).await, Missing);
    assert_eq!(s.check(Claude, &tmp.path().join("missing")).await, Missing);
    assert_eq!(s.check(Codex, Path::new("relative")).await, Missing);
}

#[tokio::test]
async fn malformed_claude_miss_and_project_scope_are_not_addable() {
    let s = setup();
    let tmp = tempfile::tempdir().unwrap();
    for (body, status) in [
        (
            "echo 'No MCP server named netcatty-external-2' >&2; exit 1".to_owned(),
            Error,
        ),
        ("echo 'network unavailable' >&2; exit 1".into(), Error),
        (
            format!(
                "cat <<'END'\nScope: Project config\nCommand: {}\nArgs: {}\nEND",
                s.executable,
                s.args().join(" ")
            ),
            Conflict,
        ),
        (
            format!(
                "cat <<'END'\nCommand: {}\nArgs: {} --extra\nEND",
                s.executable,
                s.args().join(" ")
            ),
            Conflict,
        ),
    ] {
        let cli = fake(
            tmp.path(),
            &format!("if test \"$2\" != get; then : > mutation; exit 9; fi\n{body}"),
        );
        assert_eq!(s.add(Claude, &cli).await, status);
        assert!(!tmp.path().join("mutation").exists());
    }
}

#[tokio::test]
async fn output_and_time_limits_fail_closed() {
    let s = setup();
    let tmp = tempfile::tempdir().unwrap();
    let cli = fake(tmp.path(), "printf '[]'; exec /usr/bin/yes ' '");
    assert_eq!(s.check(Codex, &cli).await, Error);
    let cli = fake(tmp.path(), "exec /bin/sleep 20");
    let result = tokio::time::timeout(Duration::from_secs(5), s.check(Codex, &cli)).await;
    assert_eq!(result.unwrap(), Error);
}

#[test]
fn validate_input_and_grok_shapes() {
    let mut s = setup();
    for value in [
        json!([entry(&s)]),
        json!({"servers":[entry(&s)]}),
        json!({"mcp_servers":{(NAME):entry(&s)}}),
        json!({(NAME):entry(&s)}),
    ] {
        assert_eq!(s.list(Grok, &value.to_string()), Configured);
    }
    assert_eq!(
        s.list(
            Grok,
            &format!("{NAME}: {} {}", s.executable, s.args().join(" "))
        ),
        Configured
    );
    assert_eq!(s.list(Grok, "unrecognized"), Error);
    assert_eq!(s.list(Grok, r#"{"error":"client not initialized"}"#), Error);
    assert_eq!(s.list(Grok, r#"{"servers":[],"mcpServers":{}}"#), Error);
    assert!(s.command(Cursor).is_empty());
    s.profile = "x; arbitrary".into();
    assert!(s.command(Claude).is_empty());
    s.profile = uuid::Uuid::new_v4().to_string();
    s.executable = "relative".into();
    assert!(s.command(Codex).is_empty());
}
