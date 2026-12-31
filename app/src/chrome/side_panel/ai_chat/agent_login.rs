//! Non-interactive CLI status probes. Only a typed decision leaves this module.
use std::process::Stdio;
use std::time::Duration;

pub(crate) async fn signed_in(agent: &str, path: &str) -> Option<bool> {
    let args: &[&str] = match agent {
        "agy" => &["login", "--status"],
        "claude" => &["auth", "status", "--json"],
        _ => return None,
    };
    let mut cmd = netcatty_transport::ai_managed_agents::agent_command(path).ok()?;
    cmd.args(args)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(any(test, feature = "ui-tests"))]
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", std::path::Path::new(path).parent()?);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let stderr = child.stderr.take()?;
    tokio::time::timeout(Duration::from_secs(8), async {
        let (out, err, status) = tokio::join!(
            super::first_bytes(stdout),
            super::first_bytes(stderr),
            child.wait()
        );
        let status = status.ok()?;
        let out = out?;
        match agent {
            "claude" => {
                serde_json::from_slice::<serde_json::Value>(&out).ok()?["loggedIn"].as_bool()
            }
            "agy" => {
                let mut bytes = out;
                bytes.extend(err?);
                let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
                if status.code() == Some(1) && text.contains("not signed in") {
                    Some(false)
                } else if status.success()
                    && text.contains("signed in")
                    && !text.contains("not signed in")
                {
                    Some(true)
                } else {
                    None
                }
            }
            _ => None,
        }
    })
    .await
    .ok()
    .flatten()
}
