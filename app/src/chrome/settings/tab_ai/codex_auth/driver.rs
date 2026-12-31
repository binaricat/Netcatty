//! Only typed status and an approved HTTPS sign-in URL may leave the CLI reader.
//! Never forward auth.json, config contents, env values or raw process output.
use netcatty_domain::cli_runtime::CodexIntegration;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Child,
};

pub(super) struct Client {
    pub path: PathBuf,
    pub extra: BTreeMap<String, String>,
}
pub(super) struct Custom {
    pub provider: String,
    pub missing: Option<String>,
}
pub(super) struct Status {
    pub state: CodexIntegration,
    pub custom: Option<Custom>,
}
pub(super) type Result<T> = std::result::Result<T, ()>;
const MAX_OUTPUT: usize = 64 * 1024;

pub(super) fn valid_url(raw: &str) -> Option<String> {
    if raw.len() > 8192 || raw.contains(['\\', '@']) || raw.chars().any(char::is_control) {
        return None;
    }
    let url = url::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("auth.openai.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || !matches!(
            url.path(),
            "/oauth/authorize" | "/authorize" | "/codex/device" | "/device"
        )
    {
        return None;
    }
    for (key, v) in url.query_pairs() {
        if key == "redirect_uri" {
            let redirect = url::Url::parse(&v).ok()?;
            if !matches!(
                redirect.host_str(),
                Some("localhost" | "127.0.0.1" | "[::1]")
            ) || redirect.scheme() != "http"
                || !redirect.username().is_empty()
                || redirect.password().is_some()
            {
                return None;
            }
        }
    }
    Some(url.to_string())
}

pub(super) fn first_url(bytes: &[u8], eof: bool) -> Option<String> {
    static ANSI: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\x1B\[[0-9;?]*[a-zA-Z]").unwrap());
    let text = String::from_utf8_lossy(bytes);
    let clean = ANSI.replace_all(&text, "");
    for (start, _) in clean.match_indices("https://") {
        let rest = &clean[start..];
        if start != 0 && !clean[..start].ends_with([' ', '\n', '\r', '\t', '<', '(']) {
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '>' | '"' | '\''));
        if end.is_none() && !eof {
            continue;
        }
        if let Some(url) = valid_url(&rest[..end.unwrap_or(rest.len())]) {
            return Some(url);
        }
    }
    None
}

fn normalize(text: &str) -> CodexIntegration {
    let s = text.to_ascii_lowercase();
    if s.contains("logged in using chatgpt") {
        CodexIntegration::ChatGpt
    } else if s.contains("logged in using an api key") || s.contains("logged in using api key") {
        CodexIntegration::ApiKey
    } else if s.contains("not logged in") {
        CodexIntegration::NotLoggedIn
    } else {
        CodexIntegration::Unknown
    }
}

fn custom_provider(text: &str, present: impl Fn(&str) -> bool) -> Option<Custom> {
    let data: toml::Value = toml::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let name = data.get("model_provider")?.as_str()?.trim();
    if name == "openai" || name.is_empty() {
        return None;
    }
    let entry = data.get("model_providers")?.get(name)?.as_table()?;
    let field = |key: &str| {
        entry
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let safe = |s: &str| {
        !s.starts_with("sk-")
            && s.len() <= 80
            && s.chars().all(|c| c.is_alphanumeric() || " _.-".contains(c))
    };
    let display = field("name").unwrap_or(name);
    let provider = if safe(display) { display } else { "…" };
    let missing = field("env_key")
        .filter(|key| field("api_key").is_none() && !present(key))
        .map(|key| {
            if safe(key) {
                key.to_owned()
            } else {
                "…".into()
            }
        });
    Some(Custom {
        provider: provider.into(),
        missing,
    })
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0.id() {
            // This child is the leader of its own process group.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
        let _ = self.0.start_kill();
    }
}

async fn read(
    mut stream: impl AsyncRead + Unpin,
    link: Option<&async_channel::Sender<String>>,
) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut buf = [0u8; 4096];
    let mut sent = false;
    loop {
        let n = stream.read(&mut buf).await.map_err(|_| ())?;
        if output.len() + n > MAX_OUTPUT {
            return Err(());
        }
        output.extend_from_slice(&buf[..n]);
        if let Some(link) = link.filter(|_| !sent) {
            if let Some(url) = first_url(&output, n == 0) {
                let _ = link.try_send(url);
                sent = true;
            }
        }
        if n == 0 {
            return Ok(output);
        }
    }
}

impl Client {
    fn variable(&self, name: &str) -> Option<String> {
        if let Some(value) = self.extra.get(name) {
            return Some(value.clone());
        }
        #[cfg(not(any(test, feature = "ui-tests")))]
        {
            std::env::var(name).ok()
        }
        #[cfg(any(test, feature = "ui-tests"))]
        {
            None
        }
    }
    fn paths(&self) -> Result<(PathBuf, PathBuf)> {
        if !self.path.is_absolute() {
            return Err(());
        }
        #[cfg(any(test, feature = "ui-tests"))]
        {
            let temp = std::env::temp_dir().canonicalize().map_err(|_| ())?;
            let path = self.path.canonicalize().map_err(|_| ())?;
            let home = path
                .parent()
                .filter(|p| p.starts_with(&temp) && *p != temp)
                .ok_or(())?;
            Ok((home.to_owned(), home.join(".codex")))
        }
        #[cfg(not(any(test, feature = "ui-tests")))]
        {
            let home = self
                .variable("HOME")
                .or_else(|| self.variable("USERPROFILE"))
                .map(PathBuf::from)
                .or_else(dirs::home_dir)
                .filter(|p| p.is_absolute())
                .ok_or(())?;
            let codex = self
                .variable("CODEX_HOME")
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex"));
            if !codex.is_absolute() {
                return Err(());
            }
            Ok((home, codex))
        }
    }
    async fn run(
        &self,
        args: &[&str],
        link: Option<&async_channel::Sender<String>>,
    ) -> Result<(bool, CodexIntegration)> {
        let (ok, out, err) = self.output(args, link, None).await?;
        Ok((
            ok,
            normalize(&format!(
                "{}\n{}",
                String::from_utf8_lossy(&out),
                String::from_utf8_lossy(&err)
            )),
        ))
    }

    async fn output(
        &self,
        args: &[&str],
        link: Option<&async_channel::Sender<String>>,
        cwd: Option<&Path>,
    ) -> Result<(bool, Vec<u8>, Vec<u8>)> {
        let (home, codex) = self.paths()?;
        let mut cmd = netcatty_transport::ai_managed_agents::agent_command(&self.path).map_err(|_| ())?;
        cmd.args(args)
            .current_dir(cwd.unwrap_or(&home))
            .env_clear()
            .env("HOME", &home)
            .env("CODEX_HOME", &codex)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(any(test, feature = "ui-tests"))]
        cmd.env("PATH", "/usr/bin:/bin");
        #[cfg(not(any(test, feature = "ui-tests")))]
        for name in [
            "PATH",
            "SystemRoot",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "TEMP",
            "TMPDIR",
            "LANG",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "NO_PROXY",
            "HTTP_PROXY",
            "SSL_CERT_FILE",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
        ] {
            if let Some(value) = self.variable(name) {
                cmd.env(name, value);
            }
        }
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = Running(cmd.spawn().map_err(|_| ())?);
        let out = child.0.stdout.take().ok_or(())?;
        let err = child.0.stderr.take().ok_or(())?;
        let timeout = if link.is_some() { 300 } else { 12 };
        tokio::time::timeout(Duration::from_secs(timeout), async {
            let (a, b) = tokio::try_join!(read(out, link), read(err, link))?;
            let result = child.0.wait().await.map_err(|_| ())?;
            Ok((result.success(), a, b))
        })
        .await
        .map_err(|_| ())?
    }
    // Only an explicit refresh or successful sign-in may initiate a model turn.
    // Keep local detection offline, including after a cancelled login.
    pub async fn validate(
        &self,
        cached: Option<Verified>,
    ) -> Result<(Status, Option<Verified>, bool)> {
        let mut status = self.status().await?;
        if status.state != CodexIntegration::ChatGpt {
            return Ok((status, None, false));
        }
        let (_, dir) = self.paths()?;
        if let Some(custom) = self.config(&dir).await {
            status.custom = Some(custom);
            return Ok((status, None, false));
        }
        let stamp = identity(&dir).await;
        if let Some(previous) =
            cached.filter(|v| v.at.elapsed() < Duration::from_secs(10) && Some(v.stamp) == stamp)
        {
            return Ok((status, Some(previous), false));
        }
        let Ok(cwd) = tempfile::tempdir() else {
            return Ok((status, None, true));
        };
        let result = self
            .output(
                &[
                    "exec",
                    "--json",
                    "--skip-git-repo-check",
                    "--sandbox",
                    "read-only",
                    "--ephemeral",
                    "-c",
                    "mcp_servers={}",
                    "ping",
                ],
                None,
                Some(cwd.path()),
            )
            .await;
        let verdict = match result {
            Ok((ok, bytes, _)) => verdict(ok, &bytes),
            Err(()) => None,
        };
        if stamp != identity(&dir).await {
            return Ok((self.status().await?, None, false));
        }
        match verdict {
            Some(true) => Ok((
                status,
                stamp.map(|stamp| Verified {
                    stamp,
                    at: std::time::Instant::now(),
                }),
                false,
            )),
            Some(false) => {
                // Only report the session as expired. Deleting a shared CLI login
                // requires the user's explicit logout action.
                status.state = CodexIntegration::NotLoggedIn;
                Ok((status, None, false))
            }
            None => Ok((status, None, true)),
        }
    }

    pub async fn status(&self) -> Result<Status> {
        let (_, state) = self.run(&["login", "status"], None).await?;
        if state == CodexIntegration::ChatGpt {
            return Ok(Status {
                state,
                custom: None,
            });
        }
        let (_, codex) = self.paths()?;
        if let Some(custom) = self.config(&codex).await {
            return Ok(Status {
                state: CodexIntegration::CustomConfig {
                    incomplete: custom.missing.is_some(),
                },
                custom: Some(custom),
            });
        }
        Ok(Status {
            state,
            custom: None,
        })
    }
    async fn config(&self, dir: &Path) -> Option<Custom> {
        let file = dir.join("config.toml");
        let meta = tokio::fs::symlink_metadata(&file).await.ok()?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return None;
        }
        #[cfg(any(test, feature = "ui-tests"))]
        if !file.canonicalize().ok()?.starts_with(self.paths().ok()?.0) {
            return None;
        }
        let mut data = String::new();
        tokio::fs::File::open(file)
            .await
            .ok()?
            .take(1024 * 1024 + 1)
            .read_to_string(&mut data)
            .await
            .ok()?;
        if data.len() > 1024 * 1024 {
            return None;
        }
        custom_provider(&data, |name| {
            self.variable(name).is_some_and(|v| !v.trim().is_empty())
        })
    }
    pub async fn login(&self, tx: async_channel::Sender<String>) -> Result<()> {
        let _guard = LOGIN.try_lock().map_err(|_| ())?;
        self.run(&["login"], Some(&tx))
            .await?
            .0
            .then_some(())
            .ok_or(())
    }
    pub async fn logout(&self) -> Result<()> {
        let _guard = LOGIN.try_lock().map_err(|_| ())?;
        self.run(&["logout"], None).await?.0.then_some(()).ok_or(())
    }
}

static LOGIN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Stamp = (std::time::SystemTime, u64);
#[derive(Clone, Copy)]
pub(super) struct Verified {
    stamp: Stamp,
    at: std::time::Instant,
}
async fn identity(dir: &Path) -> Option<Stamp> {
    let meta = tokio::fs::symlink_metadata(dir.join("auth.json"))
        .await
        .ok()?;
    meta.is_file()
        .then_some((meta.modified().ok()?, meta.len()))
}

// Accept only terminal JSON events. Model content and stderr are untrusted.
fn verdict(ok: bool, bytes: &[u8]) -> Option<bool> {
    for line in bytes.split(|b| *b == b'\n').rev() {
        let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        match event["type"].as_str() {
            Some("turn.completed") => return ok.then_some(true),
            Some("turn.failed") => {
                let error = &event["error"];
                let message = error["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                return [
                    "invalid_token",
                    "invalid_grant",
                    "token_expired",
                    "refresh_token_reused",
                    "refresh_token_expired",
                    "token_revoked",
                    "401 unauthorized",
                ]
                .iter()
                .any(|code| error["code"] == *code || message.contains(code))
                .then_some(false);
            }
            _ => {}
        }
    }
    None
}
