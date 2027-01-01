//! Local MCP registration. Only an unambiguous absence permits an add.
//! Client output can contain credentials; never log it or forward it to the UI.
use serde_json::{json, Value};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

const NAME: &str = "netcatty-external";
const MAX_OUTPUT: u64 = 1024 * 1024;
static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(target_os = "linux")]
pub(crate) fn client_executable(exe: &Path, appdir: &Path, image: &Path) -> std::path::PathBuf {
    // AppRun resolves into a per-launch mount. Ignore inherited AppImage
    // variables unless this process is the entry point of that AppDir.
    if appdir.is_absolute()
        && image.is_absolute()
        && exe == appdir.join("usr/lib/netcatty/netcatty")
        && appdir.join("AppRun").canonicalize().is_ok_and(|path| path == exe)
        && image.is_file()
    {
        return image.to_owned();
    }
    exe.to_owned()
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Client {
    Codex,
    Claude,
    Grok,
    Cursor,
    Other,
}
#[derive(Clone)]
pub struct Setup {
    pub executable: String,
    pub profile: String,
}
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Status {
    Missing,
    Ready,
    Configured,
    Conflict,
    Error,
}

impl Setup {
    pub(crate) fn valid(&self) -> bool {
        Path::new(&self.executable).is_absolute()
            && !self.executable.chars().any(char::is_control)
            && uuid::Uuid::parse_str(&self.profile).is_ok_and(|id| id.to_string() == self.profile)
    }
    pub(crate) fn args(&self) -> [&str; 3] {
        ["--mcp-stdio", "--client-profile", &self.profile]
    }

    fn add_args(&self, client: Client) -> Vec<&str> {
        let mut args = vec!["mcp", "add"];
        if client == Client::Claude {
            args.extend(["-s", "user"]);
        }
        args.extend([NAME, "--", &self.executable]);
        args.extend(self.args());
        args
    }

    /// Display only. Execution always passes a separate argv directly to the CLI.
    pub fn command(&self, client: Client) -> String {
        if !self.valid() {
            return String::new();
        }
        let binary = match client {
            Client::Codex => "codex",
            Client::Claude => "claude",
            Client::Grok => "grok",
            Client::Other | Client::Cursor => return String::new(),
        };
        #[cfg(windows)]
        {
            // PowerShell single-quoted literals preserve backslashes and dollar signs.
            let scope = if client == Client::Claude {
                " -s user"
            } else {
                ""
            };
            format!(
                "{binary} mcp add{scope} {NAME} -- '{}' {}",
                self.executable.replace('\'', "''"),
                self.args().join(" ")
            )
        }
        #[cfg(unix)]
        shell_words::join(std::iter::once(binary).chain(self.add_args(client)))
    }

    // CLI probes can start a configured server or create state. During Windows
    // discovery read only the user config; the CLI remains the sole writer and
    // rechecks its effective configuration inside the install lock.
    #[cfg(windows)]
    pub async fn windows_status(&self, client: Client, home: &Path) -> Status {
        let (key, default, file, section) = match client {
            Client::Codex => ("CODEX_HOME", ".codex", "config.toml", "mcp_servers"),
            Client::Claude => ("CLAUDE_CONFIG_DIR", "", ".claude.json", "mcpServers"),
            Client::Grok => ("GROK_HOME", ".grok", "config.toml", "mcp_servers"),
            _ => return Status::Missing,
        };
        let mut dir = home.join(default);
        if !cfg!(any(test, feature = "ui-tests")) {
            if let Some(value) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                dir = value.into();
            }
        }
        if !dir.is_absolute() || !self.valid() {
            return Status::Error;
        }
        let input = match tokio::fs::File::open(dir.join(file)).await {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Status::Ready,
            Err(_) => return Status::Error,
        };
        let Ok(raw) = bounded(input).await else {
            return Status::Error;
        };
        let config = if client == Client::Claude {
            serde_json::from_str::<Value>(&raw).ok()
        } else {
            toml::from_str::<toml::Table>(&raw)
                .ok()
                .and_then(|t| serde_json::to_value(t).ok())
        };
        let Some(config) = config.filter(Value::is_object) else {
            return Status::Error;
        };
        let Some(entries) = config.get(section) else {
            return Status::Ready;
        };
        let Some(entries) = entries.as_object() else {
            return Status::Error;
        };
        let Some(entry) = entries.get(NAME) else {
            return Status::Ready;
        };
        self.stdio_entry(entry, entry)
    }

    pub async fn check(&self, client: Client, cli: &Path) -> Status {
        if matches!(client, Client::Cursor | Client::Other) {
            return Status::Missing;
        }
        if !self.valid() {
            return Status::Error;
        }
        if client == Client::Claude {
            return match run(cli, &["mcp", "get", NAME]).await {
                Ok(result) => self.claude(result),
                Err(status) => status,
            };
        }
        let result = match run(cli, &["mcp", "list", "--json"]).await {
            Ok(result) if result.success => result,
            Ok(_) if client == Client::Grok => match run(cli, &["mcp", "list"]).await {
                Ok(result) if result.success => result,
                _ => return Status::Error,
            },
            Ok(_) => return Status::Error,
            Err(status) => return status,
        };
        self.list(client, &result.stdout)
    }

    pub async fn add(&self, client: Client, cli: &Path) -> Status {
        // Serialize installers in this process and re-check inside the lock, even if
        // the user opened the dialog before a different window installed a server.
        let _guard = INSTALL.lock().await;
        let status = self.check(client, cli).await;
        if status != Status::Ready {
            return status;
        }
        let result = match run(cli, &self.add_args(client)).await {
            Ok(result) => result,
            Err(status) => return status,
        };
        match self.check(client, cli).await {
            Status::Configured if result.success => Status::Configured,
            Status::Conflict => Status::Conflict,
            _ => Status::Error,
        }
    }

    fn list(&self, client: Client, raw: &str) -> Status {
        let mut entries = match serde_json::from_str::<Value>(raw) {
            Ok(v) => v,
            Err(_) if client == Client::Grok => return self.grok_lines(raw),
            Err(_) => return Status::Error,
        };
        if client == Client::Grok {
            let mut keys = ["servers", "mcp_servers", "mcpServers"]
                .into_iter()
                .filter(|&k| entries.get(k).is_some());
            if let Some(key) = keys.next() {
                if keys.next().is_some() || entries.get("error").is_some() {
                    return Status::Error;
                }
                entries = entries[key].take();
            }
            if let Some(map) = entries.as_object() {
                if let Some(server) = map.get(NAME) {
                    return self.entry(client, server);
                }
                return if map.iter().all(|(name, v)| {
                    !name.trim().is_empty()
                        && v.is_object()
                        && ["command", "transport", "url"]
                            .iter()
                            .any(|k| v.get(k).is_some())
                }) {
                    Status::Ready
                } else {
                    Status::Error
                };
            }
        }
        let Some(list) = entries.as_array() else {
            return Status::Error;
        };
        let mut matched = None;
        for item in list {
            let name = item
                .get("name")
                .or_else(|| (client == Client::Grok).then(|| &item["id"]))
                .and_then(Value::as_str);
            let Some(name) = name.filter(|n| !n.trim().is_empty() && n.trim() == *n) else {
                return Status::Error;
            };
            if name == NAME {
                if matched.is_some() {
                    return Status::Conflict;
                }
                matched = Some(item);
            }
        }
        matched.map_or(Status::Ready, |item| self.entry(client, item))
    }

    fn entry(&self, client: Client, entry: &Value) -> Status {
        let transport = entry.get("transport").unwrap_or(entry);
        if client == Client::Codex && entry["transport"]["type"] != "stdio" {
            return Status::Conflict;
        }
        self.stdio_entry(entry, transport)
    }

    fn stdio_entry(&self, entry: &Value, transport: &Value) -> Status {
        if entry.get("enabled").is_some_and(|flag| flag != true)
            || transport.get("type").is_some_and(|t| t != "stdio")
            || !entry["url"].is_null()
            || !transport["url"].is_null()
            || transport["command"] != self.executable
            || transport["args"] != json!(self.args())
        {
            return Status::Conflict;
        }
        Status::Configured
    }

    fn grok_lines(&self, raw: &str) -> Status {
        let text = raw.trim();
        if matches!(
            text.trim_end_matches('.').to_ascii_lowercase().as_str(),
            "no mcp servers configured" | "no mcp servers found" | "no servers configured"
        ) {
            return Status::Ready;
        }
        // Do not infer absence from a changed human-readable format.
        let mut matching = text.lines().filter_map(|line| {
            let line = line.trim().strip_prefix(NAME)?;
            line.strip_prefix(':')
                .or_else(|| line.strip_prefix(char::is_whitespace))
                .map(str::trim)
        });
        match matching.next() {
            Some(cmd) if matching.next().is_none() && self.matches_command(cmd) => {
                Status::Configured
            }
            Some(_) => Status::Conflict,
            None => Status::Error,
        }
    }

    fn matches_command(&self, cmd: &str) -> bool {
        let args = self.args();
        let Some(head) = cmd.trim().strip_suffix(&args.join(" ")) else {
            return false;
        };
        head.ends_with(char::is_whitespace) && self.same_executable(head.trim_end())
    }

    fn same_executable(&self, cmd: &str) -> bool {
        cmd == self.executable
            || shell_words::split(cmd).is_ok_and(|parts| parts == [self.executable.as_str()])
    }

    fn claude(&self, result: Output) -> Status {
        let output = format!("{}\n{}", result.stdout, result.stderr);
        if !result.success {
            let text = output.trim().to_ascii_lowercase();
            // Claude Code 2.1 appends either a hint or the other configured names.
            if let Some(detail) = text.strip_prefix("no mcp server named \"netcatty-external\". ") {
                if detail == "run `claude mcp add` to add one."
                    || detail
                        .strip_prefix("configured servers: ")
                        .is_some_and(|names| {
                            names.split(',').all(|name| {
                                let name = name.trim();
                                !name.is_empty()
                                    && name != NAME
                                    && !name.contains(char::is_whitespace)
                            }) && !names.contains(['\r', '\n'])
                        })
                {
                    return Status::Ready;
                }
            }
            for prefix in ["no mcp server found with name:", "no mcp server named"] {
                if let Some(rest) = text.strip_prefix(prefix) {
                    if matches!(
                        rest.trim(),
                        NAME | "\"netcatty-external\"" | "'netcatty-external'"
                    ) {
                        return Status::Ready;
                    }
                }
            }
            return Status::Error;
        }
        let mut command = None;
        let mut args = None;
        for line in output.lines() {
            let Some((key, value)) = line.trim().split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.to_ascii_lowercase().as_str() {
                "scope"
                    if !value
                        .split_whitespace()
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case("user")) =>
                {
                    return Status::Conflict
                }
                "type" if !value.eq_ignore_ascii_case("stdio") => return Status::Conflict,
                "command" if command.replace(value).is_some() => return Status::Conflict,
                "arg" | "args" if args.replace(value).is_some() => return Status::Conflict,
                _ => {}
            }
        }
        let matches = match (command, args) {
            (Some(cmd), Some(args)) => {
                self.same_executable(cmd)
                    && shell_words::split(args).is_ok_and(|parsed| parsed == self.args())
            }
            (Some(cmd), None) => self.matches_command(cmd),
            (None, None) => output
                .trim()
                .strip_prefix("netcatty-external:")
                .is_some_and(|v| self.matches_command(v.trim_end_matches(" - connected"))),
            _ => false,
        };
        if matches {
            Status::Configured
        } else {
            Status::Conflict
        }
    }
}

struct Output {
    success: bool,
    stdout: String,
    stderr: String,
}

async fn bounded(pipe: impl AsyncRead + Unpin) -> io::Result<String> {
    let mut result = String::new();
    pipe.take(MAX_OUTPUT + 1)
        .read_to_string(&mut result)
        .await?;
    if result.len() as u64 > MAX_OUTPUT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(result)
}

async fn run(cli: &Path, args: &[&str]) -> Result<Output, Status> {
    if !cli.is_absolute() {
        return Err(Status::Missing);
    }
    let mut cmd = Command::new(cli);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    cmd.args(args)
        .kill_on_drop(true)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(any(test, feature = "ui-tests"))]
    {
        let temp = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| Status::Error)?;
        let bin = cli.canonicalize().map_err(|_| Status::Missing)?;
        let root = bin
            .parent()
            .filter(|p| p.starts_with(&temp) && *p != temp)
            .ok_or(Status::Error)?;
        cmd.current_dir(root)
            .env("HOME", root)
            .env("PATH", "/usr/bin:/bin");
    }
    #[cfg(not(any(test, feature = "ui-tests")))]
    {
        // Locate the client's own configuration without forwarding API keys or
        // inherited loader/runtime overrides. Never inspect a project's MCP files.
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or(Status::Error)?;
        cmd.current_dir(&home).env("HOME", &home);
        #[cfg(windows)]
        for key in [
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "SystemRoot",
            "TEMP",
            "TMP",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        for key in [
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "CODEX_HOME",
            "CLAUDE_CONFIG_DIR",
            "GROK_HOME",
            "TMPDIR",
            "LANG",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let entries = cli
            .parent()
            .map(Path::to_owned)
            .into_iter()
            .chain(std::env::split_paths(&path).filter(|p| p.is_absolute()));
        cmd.env(
            "PATH",
            std::env::join_paths(entries).map_err(|_| Status::Error)?,
        );
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            Status::Missing
        } else {
            Status::Error
        }
    })?;
    let stdout = child.stdout.take().ok_or(Status::Error)?;
    let stderr = child.stderr.take().ok_or(Status::Error)?;
    let limit = if cfg!(test) {
        Duration::from_secs(2)
    } else {
        Duration::from_secs(12)
    };
    let (status, stdout, stderr) = tokio::time::timeout(limit, async {
        tokio::try_join!(child.wait(), bounded(stdout), bounded(stderr))
    })
    .await
    .map_err(|_| Status::Error)?
    .map_err(|_| Status::Error)?;
    Ok(Output {
        success: status.success(),
        stdout,
        stderr,
    })
}

#[cfg(all(test, unix))]
#[path = "mcp_clients_tests.rs"]
mod tests;

#[cfg(test)]
#[test]
fn claude_missing_server_requires_an_unambiguous_diagnostic() {
    let setup = Setup {
        executable: String::new(),
        profile: String::new(),
    };
    for (detail, expected) in [
        ("Configured servers: sentinel, another", Status::Ready),
        ("Run `claude mcp add` to add one.", Status::Ready),
        (
            "Configured servers: other, netcatty-external",
            Status::Error,
        ),
        ("Configured servers: sentinel\nerror", Status::Error),
        ("Unknown error", Status::Error),
    ] {
        assert_eq!(
            setup.claude(Output {
                success: false,
                stdout: String::new(),
                stderr: format!("No MCP server named \"{NAME}\". {detail}\r\n"),
            }),
            expected
        );
    }
}

#[cfg(all(test, windows))]
#[tokio::test]
async fn windows_inspection_is_read_only_and_distinguishes_profiles() {
    let home = tempfile::tempdir().unwrap();
    let setup = Setup {
        executable: r"C:\Bob's Apps\Netcatty.exe".into(),
        profile: uuid::Uuid::new_v4().to_string(),
    };
    assert!(setup
        .command(Client::Claude)
        .contains(r"-s user netcatty-external -- 'C:\Bob''s Apps\Netcatty.exe'"));
    for (client, file) in [
        (Client::Codex, ".codex/config.toml"),
        (Client::Grok, ".grok/config.toml"),
        (Client::Claude, ".claude.json"),
    ] {
        let path = home.path().join(file);
        assert_eq!(
            setup.windows_status(client, home.path()).await,
            Status::Ready
        );
        assert!(!path.exists());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let config = if client == Client::Claude {
            json!({"mcpServers":{(NAME):{"command":setup.executable,"args":setup.args()}}})
                .to_string()
        } else {
            format!(
                "[mcp_servers.{NAME}]\ncommand = {}\nargs = {}",
                json!(setup.executable),
                json!(setup.args())
            )
        };
        for (text, expected) in [
            (config.clone(), Status::Configured),
            (
                config.replace(&setup.profile, "different"),
                Status::Conflict,
            ),
            ("[".into(), Status::Error),
        ] {
            std::fs::write(&path, &text).unwrap();
            assert_eq!(setup.windows_status(client, home.path()).await, expected);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }
}
