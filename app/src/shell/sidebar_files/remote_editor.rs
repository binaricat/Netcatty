//! Remote external editor launcher (`bridge` shared SSH channel multiplexer + `direct` mode),
//! matching `domain/externalEditor.ts` & `electron/bridges/externalEditorBridge.cjs`.

use anyhow::{ensure, Context, Result};
use netcatty_transport::ssh::channel_bridge::{
    global_ssh_channel_bridge, is_valid_bridge_hostname, BridgeTargetRequest, SshChannelBridge,
};
use netcatty_transport::ssh::external_editor::{
    build_bridge_hostname_from_parts, get_ssh_bridge_config_status, install_ssh_bridge_config,
    SshBridgeConfigOptions,
};
#[cfg(test)]
use netcatty_transport::ssh::pool::global_ssh_pool;
use netcatty_transport::ssh::SshClientConnection;
use serde_json::Value;
use std::process::{Command, Stdio};
use std::sync::Arc;

fn encode(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            result.push(byte as char);
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn validate_remote_path(path: &str) -> Result<()> {
    ensure!(
        (path.starts_with('/') || path == "~" || path.starts_with("~/"))
            && path.encode_utf16().count() <= 2048
            && !path.chars().any(char::is_control),
        "Invalid remote path."
    );
    Ok(())
}

fn encode_remote_path(path: &str) -> String {
    if path == "~" {
        return "/~".to_string();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        let suffix = rest
            .split('/')
            .filter(|s| !s.is_empty())
            .map(encode)
            .collect::<Vec<_>>()
            .join("/");
        return if suffix.is_empty() {
            "/~".to_string()
        } else {
            format!("/~/{suffix}")
        };
    }
    path.split('/')
        .enumerate()
        .map(|(i, s)| {
            if i == 1 && s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.ends_with(':') {
                s.into()
            } else {
                encode(s)
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn format_direct_authority(hostname: &str, username: &str, port: u16) -> Result<String> {
    let valid = |s: &str| {
        !s.starts_with('-') && s.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c))
    };
    let host = hostname
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    ensure!(!host.is_empty(), "Missing hostname.");
    let host = if host.contains(':') {
        let (address, zone) = host.split_once('%').unwrap_or((host, ""));
        ensure!(
            address.parse::<std::net::Ipv6Addr>().is_ok() && valid(zone),
            "Invalid IPv6 address."
        );
        format!("[{host}]")
    } else {
        ensure!(valid(host), "Invalid remote hostname.");
        host.into()
    };
    ensure!(valid(username), "Invalid remote username.");
    let mut authority = if username.is_empty() {
        host
    } else {
        format!("{}@{host}", encode(username))
    };
    if port != 22 {
        authority.push_str(&format!(":{port}"));
    }
    Ok(authority)
}

fn block_on_bridge<F: std::future::Future<Output = T> + Send, T: Send>(fut: F) -> Result<T> {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        return match handle.runtime_flavor() {
            tokio::runtime::RuntimeFlavor::MultiThread => {
                Ok(tokio::task::block_in_place(|| handle.block_on(fut)))
            }
            _ => Ok(std::thread::scope(|s| {
                s.spawn(|| handle.block_on(fut)).join().unwrap()
            })),
        };
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Creating Tokio runtime for SSH bridge")?;
    Ok(rt.block_on(fut))
}

#[cfg(test)]
fn resolve_pool_connection(hostname: &str, username: &str, port: u16) -> Option<Arc<SshClientConnection>> {
    global_ssh_pool()
        .find_live_connection_by_tuple(hostname, port, username)
        .filter(|conn| !conn.is_disconnected())
}

#[cfg(test)]
pub(super) fn launch(
    config: Option<&Value>,
    hostname: &str,
    username: &str,
    port: u16,
    path: &str,
    directory: bool,
) -> Result<()> {
    let cfg = crate::external_editor::normalize(config);
    if cfg["connectionMode"].as_str() == Some("direct") {
        return launch_inner(
            config,
            None,
            None,
            hostname,
            username,
            port,
            path,
            if directory { "dir" } else { "file" },
            None,
        );
    }
    let conn = resolve_pool_connection(hostname, username, port).context(
        "Remote editor connection sharing requires an active SSH session for this host. Reconnect or switch to Direct SSH in Settings.",
    )?;
    launch_connected(config, &conn, None, path, directory)
}

#[allow(dead_code)]
pub(super) fn launch_connected(
    config: Option<&Value>,
    connection: &Arc<SshClientConnection>,
    host_id: Option<&str>,
    path: &str,
    directory: bool,
) -> Result<()> {
    launch_connected_kind(config, connection, host_id, path, if directory { "dir" } else { "file" })
}

pub(super) fn launch_connected_kind(
    config: Option<&Value>,
    connection: &Arc<SshClientConnection>,
    host_id: Option<&str>,
    path: &str,
    kind: &str,
) -> Result<()> {
    let (hostname, port, username) = connection.peer_endpoint();
    launch_inner(
        config,
        Some(connection),
        host_id,
        hostname,
        username,
        port,
        path,
        kind,
        None,
    )
}

pub(super) struct BridgeLaunchContext<'a> {
    pub(super) bridge: &'a Arc<SshChannelBridge>,
    pub(super) config_options: &'a SshBridgeConfigOptions,
}

fn resolve_editor_binary(binary: std::path::PathBuf, preset: &str) -> Option<std::path::PathBuf> {
    let check = |path: std::path::PathBuf| {
        if cfg!(target_os = "macos")
            && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("app"))
            && path.is_dir()
        {
            if let Some(cli) = crate::external_editor::bundle_cli(&path, preset) {
                return executable_file(cli);
            }
            return Some(path);
        }
        executable_file(path)
    };
    if binary.components().count() == 1 && binary.file_name().is_some() {
        // A user may have entered a command name instead of an absolute path.
        std::env::split_paths(&std::env::var_os("PATH")?)
            .find_map(|dir| check(dir.join(&binary)))
    } else {
        check(binary)
    }
}

fn executable_file(path: std::path::PathBuf) -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    let path = if path.extension().is_none() { path.with_extension("exe") } else { path };
    let meta = std::fs::metadata(&path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 { return None; }
    }
    meta.is_file().then_some(path)
}

pub(crate) const WINDOWS_BATCH_LAUNCHER_ERROR: &str =
    "Windows batch launchers (.cmd/.bat) are not supported for remote editor launches. Configure the native .exe executable instead.";

/// Match `externalEditorBridge.cjs:814-821`: reject Windows `.cmd`/`.bat` batch launchers so
/// untrusted remote paths never enter `cmd.exe` (which interprets `&`, `|`, `%`, `^`, etc. even
/// with `shell: false`). Strip trailing ASCII whitespace and `.` characters that Win32/NTFS
/// normalizes away (e.g. `code.cmd.`, `code.bat `).
pub(crate) fn validate_remote_editor_launcher(
    path: &std::path::Path,
    is_windows: bool,
) -> Result<()> {
    if !is_windows {
        return Ok(());
    }
    let raw = path.to_string_lossy();
    let trimmed = raw.trim_end_matches(|c: char| c == '/' || c == '\\' || c.is_ascii_whitespace());
    let name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_end_matches(|c: char| c.is_ascii_whitespace() || c == '.');
    let lower = name.to_ascii_lowercase();
    ensure!(
        !(lower.ends_with(".cmd") || lower.ends_with(".bat")),
        "{WINDOWS_BATCH_LAUNCHER_ERROR}"
    );
    Ok(())
}

fn launch_inner(
    config: Option<&Value>,
    connection: Option<&Arc<SshClientConnection>>,
    host_id: Option<&str>,
    hostname: &str,
    username: &str,
    port: u16,
    path: &str,
    kind: &str,
    bridge_ctx: Option<BridgeLaunchContext<'_>>,
) -> Result<()> {
    validate_remote_path(path)?;
    let cfg = crate::external_editor::normalize(config);
    let bridge_mode = cfg["connectionMode"].as_str() != Some("direct");

    // Match externalEditorBridge.cjs: reject a missing or disabled editor
    // before creating SSH configuration, starting the bridge or registering a target.
    let preset = cfg["defaultEditor"].as_str().unwrap_or("zed");
    let binary = cfg["editors"][preset]["executablePath"]
        .as_str()
        .filter(|p| !p.trim().is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| crate::external_editor::detect(preset))
        .context("Choose the editor executable in Settings.")?;
    validate_remote_editor_launcher(&binary, cfg!(windows))?;
    let binary = resolve_editor_binary(binary, preset)
        .context("Choose a valid editor executable in Settings.")?;
    validate_remote_editor_launcher(&binary, cfg!(windows))?;
    if let Ok(canonical) = std::fs::canonicalize(&binary) {
        validate_remote_editor_launcher(&canonical, cfg!(windows))?;
    }

    let authority = if bridge_mode {
        let conn = connection.context("No active SSH connection is available for this host.")?;
        ensure!(
            !conn.is_disconnected(),
            "The remote SSH connection has ended."
        );

        let requested_bridge_host = build_bridge_hostname_from_parts(
            None,
            hostname,
            Some(username),
            port,
            host_id,
        );
        ensure!(
            is_valid_bridge_hostname(&requested_bridge_host),
            "Invalid Netcatty SSH bridge host: {requested_bridge_host}"
        );

        let default_opts = SshBridgeConfigOptions::default();
        let (bridge, config_opts) = match bridge_ctx {
            Some(ctx) => (ctx.bridge, ctx.config_options),
            None => (global_ssh_channel_bridge(), &default_opts),
        };

        let status = get_ssh_bridge_config_status(config_opts);
        if !status.installed || !status.up_to_date {
            install_ssh_bridge_config(config_opts)
                .map_err(|e| anyhow::anyhow!("Failed to configure ~/.ssh/config for SSH bridge: {e}"))?;
        }

        let reg = block_on_bridge(bridge.register_target(BridgeTargetRequest {
            bridge_host: requested_bridge_host.clone(),
            connection: Arc::clone(conn),
            host_id: host_id.map(str::to_string),
            hostname: hostname.to_string(),
            port: if port == 0 { 22 } else { port },
            username: username.to_string(),
            user_data_dir: config_opts.user_data_dir.clone(),
        }))?
        .map_err(|e| anyhow::anyhow!("Failed to register SSH bridge target: {e}"))?;

        if is_valid_bridge_hostname(&reg.bridge_host) {
            reg.bridge_host
        } else {
            requested_bridge_host
        }
    } else {
        format_direct_authority(hostname, username, port)?
    };

    let encoded = encode_remote_path(path);
    let ssh_uri = format!("ssh://{authority}{encoded}");
    let mut args = match preset {
        "zed" => vec![ssh_uri],
        "custom" => {
            let template = cfg["editors"]["custom"]["customArgs"]
                .as_array()
                .context("Missing custom editor arguments")?;
            let pattern =
                regex::Regex::new(r"\{(sshUri|sshTarget|remotePath|encodedPath|kind)\}").unwrap();
            template
                .iter()
                .filter_map(Value::as_str)
                .filter(|arg| !arg.is_empty() && !arg.contains(['\r', '\n', '\0']))
                .map(|a| {
                    pattern
                        .replace_all(a, |c: &regex::Captures<'_>| match &c[1] {
                            "sshUri" => ssh_uri.as_str(),
                            "sshTarget" => authority.as_str(),
                            "remotePath" => path,
                            "encodedPath" => encoded.as_str(),
                            _ => kind,
                        })
                        .into_owned()
                })
                .collect()
        }
        _ => vec![
            if kind != "file" {
                "--folder-uri"
            } else {
                "--file-uri"
            }
            .into(),
            format!("vscode-remote://ssh-remote+{authority}{encoded}"),
        ],
    };
    if args.is_empty() {
        args.push(format!("ssh://{authority}{encoded}"));
    }
    let mut wait_for_open = false;
    let mut command = if cfg!(target_os = "macos")
        && binary
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        let mut cmd = Command::new("/usr/bin/open");
        cmd.arg("-a").arg(binary);
        if !(args.len() == 1
            && (args[0].starts_with("ssh://") || args[0].starts_with("vscode-remote://")))
        {
            cmd.arg("--args");
        }
        wait_for_open = true;
        cmd
    } else {
        Command::new(binary)
    };
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Starting the remote editor")?;
    if wait_for_open {
        let status = child
            .wait()
            .context("Waiting for the macOS application launcher")?;
        ensure!(
            status.success(),
            "The macOS application launcher returned {status}."
        );
    } else {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_transport::ssh::{HostKeyStore, InMemoryHostKeyStore};
    use netcatty_transport::types::{HostKeyPolicy, SshAuthMethod, SshConnectConfig};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::server;
    use std::borrow::Cow;
    use std::time::Duration;

    #[cfg(unix)]
    #[test]
    fn osc7337_launches_only_configured_mock_with_exact_editor_arguments() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let executable = root.path().join("fixture");
        std::fs::write(&executable, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.pending\" && /bin/mv \"$0.pending\" \"$0.args\"\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let output = root.path().join("fixture.args");
        for (editor, kind, expected) in [
            ("vscode", "auto", "--folder-uri\nvscode-remote://ssh-remote+ops@example.invalid/a%20b\n"),
            ("cursor", "file", "--file-uri\nvscode-remote://ssh-remote+ops@example.invalid/a%20b\n"),
            ("custom", "auto", "auto\n/a b\n"),
            ("custom", "dir", "dir\n/a b\n"),
        ] {
            let settings = serde_json::json!({
                "defaultEditor":editor, "connectionMode":"direct",
                "editors":{(editor):{"executablePath":executable,"customArgs":["{kind}","{remotePath}"]}}
            });
            launch_inner(Some(&settings), None, None, "example.invalid", "ops", 22, "/a b", kind, None).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !output.exists() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(std::fs::read_to_string(&output).unwrap(),expected);
            std::fs::remove_file(&output).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_editor_bundle_receives_the_file_uri_even_if_another_instance_is_running() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("Test editor.app");
        let binary = bundle.join("Contents/Resources/app/bin/code");
        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        std::fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.pending\" && /bin/mv \"$0.pending\" \"$0.args\"\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let settings = serde_json::json!({"defaultEditor":"vscode","connectionMode":"direct","editors":{"vscode":{"executablePath":bundle}}});
        launch(
            Some(&settings),
            "example.invalid",
            "ops",
            22,
            "/one two/doc",
            false,
        )
        .unwrap();
        let output = binary.with_file_name("code.args");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            let observed = std::fs::read_to_string(&output);
            if let Ok(args) = &observed {
                if args.ends_with('\n') {
                    assert_eq!(args,"--file-uri\nvscode-remote://ssh-remote+ops@example.invalid/one%20two/doc\n");
                    break;
                }
            }
            assert!(std::time::Instant::now()<deadline,"editor did not acknowledge its arguments: {observed:?}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[cfg(unix)]
    async fn loopback_session() -> (Arc<SshClientConnection>, u16, tokio::task::JoinHandle<()>) {
        struct NoopSshServer;
        impl server::Handler for NoopSshServer {
            type Error = russh::Error;
            async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
                Ok(server::Auth::Accept)
            }
        }

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut srv_cfg = server::Config::default();
        srv_cfg.server_id = russh::SshId::Standard(Cow::Borrowed("SSH-2.0-OpenSSH_9.9"));
        srv_cfg.auth_rejection_time = Duration::ZERO;
        srv_cfg.auth_rejection_time_initial = Some(Duration::ZERO);
        srv_cfg.keys.push(Ed25519Keypair::from_seed(&[31u8; 32]).into());
        let srv_cfg = Arc::new(srv_cfg);
        let srv_task = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = server::run_stream(srv_cfg, stream, NoopSshServer).await;
        });

        let (ev_tx, _) = async_channel::bounded(8);
        let store: Arc<dyn HostKeyStore> = Arc::new(InMemoryHostKeyStore::new());
        let cfg = SshConnectConfig {
            hostname: "127.0.0.1".into(),
            port,
            username: "deploy".into(),
            auth_method: SshAuthMethod::Password,
            password: Some("pw".into()),
            use_ssh_agent: false,
            host_key_policy: HostKeyPolicy::AcceptAll,
            ..Default::default()
        };
        let conn = Arc::new(SshClientConnection::connect(&cfg, store, ev_tx).await.unwrap());

        (conn, port, srv_task)
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unavailable_editor_leaves_ssh_config_and_bridge_untouched() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        use std::path::PathBuf;
        let (conn, port, srv_task) = loopback_session().await;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let path = home.join(".ssh/config");
        let state = tmp.path().join("state");
        let bridge = Arc::new(SshChannelBridge::new(
            netcatty_transport::ssh::channel_bridge::BridgePathOptions {
                state_dir: Some(state.clone()),
                user_data_dir: None,
            },
        ));
        let opts = SshBridgeConfigOptions {
            ssh_config_path: Some(path.clone()),
            homedir: Some(home),
            state_dir: Some(state),
            ..Default::default()
        };
        let disabled = tmp.path().join("not-executable");
        std::fs::write(&disabled, "").unwrap();
        std::fs::set_permissions(&disabled, std::fs::Permissions::from_mode(0o600)).unwrap();
        let original = b"# retain my comments\nHost fixture\n  User test\n";
        for configured in [PathBuf::new(), tmp.path().join("missing"), disabled] {
            let settings = serde_json::json!({
                "defaultEditor": "custom",
                "connectionMode": "bridge",
                "editors": { "custom": { "executablePath": configured } }
            });
            let before = std::fs::metadata(&path).ok();
            let failure = launch_inner(
                Some(&settings), Some(&conn), Some("host-99"), "127.0.0.1", "deploy",
                port, "/var/log/app config.conf", "file",
                Some(BridgeLaunchContext { bridge: &bridge, config_options: &opts }),
            ).unwrap_err();
            if let Some(meta) = before {
                assert_eq!(std::fs::read(&path).unwrap(), original);
                let after = std::fs::metadata(&path).unwrap();
                assert_eq!((meta.ino(), meta.modified().unwrap()), (after.ino(), after.modified().unwrap()));
            } else {
                assert!(!path.exists(), "a missing editor must not initialize SSH configuration");
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, original).unwrap();
            }
            assert_eq!(bridge.status().registered_targets, 0);
            assert!(failure.to_string().contains("editor executable"));
        }
        bridge.stop().await;
        let _ = conn.disconnect().await;
        srv_task.abort();
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bridge_mode_installs_ssh_config_registers_target_and_launches_editor_against_netcatty_alias() {
        use std::os::unix::fs::PermissionsExt;

        let (conn, port, srv_task) = loopback_session().await;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let ssh_cfg_path = home.join(".ssh/config");
        let bridge_state = tmp.path().join("bridge");
        let bridge = Arc::new(SshChannelBridge::new(
            netcatty_transport::ssh::channel_bridge::BridgePathOptions {
                state_dir: Some(bridge_state.clone()),
                user_data_dir: None,
            },
        ));
        let editor_bin = tmp.path().join("fake-zed");
        std::fs::write(
            &editor_bin,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.pending\" && /bin/mv \"$0.pending\" \"$0.args\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&editor_bin, std::fs::Permissions::from_mode(0o700)).unwrap();

        let cfg_opts = SshBridgeConfigOptions {
            ssh_config_path: Some(ssh_cfg_path.clone()),
            homedir: Some(home),
            state_dir: Some(bridge_state),
            ..Default::default()
        };
        let settings = serde_json::json!({
            "defaultEditor": "zed",
            "connectionMode": "bridge",
            "editors": { "zed": { "executablePath": editor_bin } }
        });

        launch_inner(
            Some(&settings),
            Some(&conn),
            Some("host-99"),
            "127.0.0.1",
            "deploy",
            port,
            "/var/log/app config.conf",
            "file",
            Some(BridgeLaunchContext {
                bridge: &bridge,
                config_options: &cfg_opts,
            }),
        )
        .unwrap();

        assert!(ssh_cfg_path.exists());
        let ssh_cfg_text = std::fs::read_to_string(&ssh_cfg_path).unwrap();
        assert!(ssh_cfg_text.contains("Host *.netcatty"));
        assert_eq!(bridge.status().registered_targets, 1);

        let args_file = editor_bin.with_file_name("fake-zed.args");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(text) = std::fs::read_to_string(&args_file) {
                if text.ends_with('\n') {
                    assert!(text.starts_with("ssh://"));
                    assert!(text.contains(".netcatty/var/log/app%20config.conf"));
                    break;
                }
            }
            assert!(std::time::Instant::now() < deadline, "fake editor did not capture args");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        bridge.stop().await;
        let _ = conn.disconnect().await;
        srv_task.abort();
    }

    #[::core::prelude::v1::test]
    fn windows_batch_launchers_are_rejected_across_case_and_trailing_dots_or_spaces() {
        use std::path::Path;

        for blocked in [
            r"C:\Tools\editor.cmd",
            r"C:\Tools\editor.bat",
            r"C:\Tools\editor.CMD",
            r"C:\Tools\editor.BAT",
            r"C:\Users\dev\AppData\Local\Programs\Microsoft VS Code\bin\code.cmd",
            r"C:\Tools\code.cmd.",
            r"C:\Tools\code.cmd...",
            r"C:\Tools\code.bat ",
            r"C:\Tools\code.cmd . ",
            "C:\\Tools\\code.BAT\t",
            r"C:\Tools\code.cmd\",
            "code.cmd",
            "code.bat.",
            "/usr/local/bin/code.cmd",
        ] {
            let err = validate_remote_editor_launcher(Path::new(blocked), true)
                .expect_err(&format!("expected Windows batch launcher {blocked:?} to be rejected"));
            assert_eq!(err.to_string(), WINDOWS_BATCH_LAUNCHER_ERROR);
            assert!(
                err.to_string().contains(".cmd/.bat"),
                "error message must mention .cmd/.bat: {err}"
            );
            // Non-Windows platforms do not route .cmd/.bat through cmd.exe.
            validate_remote_editor_launcher(Path::new(blocked), false)
                .expect(&format!("expected {blocked:?} to be allowed on non-Windows"));
        }

        for allowed in [
            r"C:\Users\dev\AppData\Local\Programs\Microsoft VS Code\Code.exe",
            r"C:\Tools\zed.EXE",
            r"C:\Tools\my.cmd.exe",
            r"C:\Tools\editor",
            "/usr/bin/code",
            "/Applications/Visual Studio Code.app",
        ] {
            validate_remote_editor_launcher(Path::new(allowed), true)
                .expect(&format!("expected native executable {allowed:?} to be allowed on Windows"));
            validate_remote_editor_launcher(Path::new(allowed), false)
                .expect(&format!("expected executable {allowed:?} to be allowed on non-Windows"));
        }
    }

    #[::core::prelude::v1::test]
    fn remote_path_with_shell_metacharacters_encodes_ampersands_and_never_reaches_batch_launcher() {
        use std::path::Path;

        let hostile_remote_path = "/tmp/report&calc.exe&report";
        validate_remote_path(hostile_remote_path).unwrap();
        let encoded = encode_remote_path(hostile_remote_path);
        assert_eq!(encoded, "/tmp/report%26calc.exe%26report");
        assert!(
            !encoded.contains('&'),
            "URI encoding must percent-encode ampersands"
        );
        let err = validate_remote_editor_launcher(Path::new(r"C:\Tools\editor.cmd"), true)
            .unwrap_err();
        assert_eq!(err.to_string(), WINDOWS_BATCH_LAUNCHER_ERROR);
    }
}
