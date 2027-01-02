//! Installed version discovery shared by open Catty panels.
use super::*;
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

#[path = "agent_login.rs"]
mod login;
#[path = "agent_paths.rs"]
mod paths;
pub(crate) use login::signed_in;
pub(crate) use paths::{matches_npm_entry, workbuddy};
pub(crate) fn workbuddy_installed() -> bool {
    paths::candidates(&[], "codebuddy", "")
        .iter()
        .any(|p| workbuddy(&p.to_string_lossy()) && p.is_file())
}

const KNOWN: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "claude"),
    ("codex", "Codex CLI", "openai"),
    ("copilot", "GitHub Copilot CLI", "copilot"),
    ("agy", "Antigravity CLI", "google"),
    ("cursor", "Cursor", "cursor"),
    ("opencode", "OpenCode", "opencode"),
    ("grok", "Grok Build", "grok"),
    ("codebuddy", "CodeBuddy Code", "codebuddy"),
    ("mimo", "MiMo Code", "mimo"),
];

#[derive(Clone)]
struct Found {
    command: &'static str,
    name: &'static str,
    icon: &'static str,
    path: String,
    version: String,
}

impl Found {
    fn env_key(&self) -> Option<&'static str> {
        match self.command {
            "claude" => Some("CLAUDE_CODE_EXECUTABLE"),
            "codebuddy" => Some("CODEBUDDY_CODE_PATH"),
            "opencode" => Some("OPENCODE_BIN"),
            "mimo" => Some("MIMOCODE_BIN"),
            _ => None,
        }
    }
    fn matches(&self, existing: &Value) -> bool {
        let basename = existing["command"]
            .as_str()
            .or_else(|| existing["cliPath"].as_str())
            .unwrap_or_default()
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_lowercase();
        existing["id"] == format!("discovered_{}", self.command)
            || basename == self.command
            || basename
                .strip_prefix(self.command)
                .is_some_and(|s| s.starts_with('.'))
            || (self.command != "claude"
                && existing["sdkBackend"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| existing["acpCommand"].as_str())
                    == Some(self.command))
    }
    fn populate(&self, row: &mut Value) {
        row["sdkBackend"] = json!(self.command);
        row["cliVersion"] = json!(self.version);
        if let Some(key) = self.env_key() {
            if !row["env"].is_object() {
                row["env"] = json!({});
            }
            row["env"][key] = json!(self.path);
        }
        if let Some(object) = row.as_object_mut() {
            object.remove("acpCommand");
            object.remove("acpArgs");
        }
    }
    fn create(&self) -> Value {
        let mut row = json!({"id":format!("discovered_{}",self.command),"name":self.name,"icon":self.icon,"command":self.path,"commandSource":"auto","available":true,"enabled":true});
        row["args"] = json!([]);
        if self.command == "cursor" {
            row["cursorAuthMode"] = json!("cli-login");
        }
        self.populate(&mut row);
        row
    }
}

#[derive(Default)]
struct Scan {
    updated: Option<Instant>,
    running: bool,
    rows: Vec<Found>,
}
#[derive(Default)]
struct Results(HashMap<PathBuf, Scan>);
impl Global for Results {}
#[cfg(test)]
pub(crate) struct FixtureDirectory(pub PathBuf);
#[cfg(test)]
impl Global for FixtureDirectory {}

pub(crate) struct SearchPaths {
    base: Vec<PathBuf>,
    login_shell: Option<PathBuf>,
}

impl SearchPaths {
    pub(crate) fn current(_cx: &App) -> Self {
        #[cfg(test)]
        {
            let fixture = _cx.try_global::<FixtureDirectory>();
            return Self {
                base: fixture.map(|f| vec![f.0.clone()]).unwrap_or_default(),
                login_shell: fixture
                    .and_then(|f| f.0.parent())
                    .map(|d| d.join("isolated-login-shell"))
                    .filter(|p| p.is_file()),
            };
        }
        #[cfg(not(test))]
        {
            let mut base = Vec::new();
            let mut shell = None;
            if cfg!(unix) {
                if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                    base.extend([home.join(".local/bin"), home.join(".npm-global/bin")]);
                }
                base.extend([
                    PathBuf::from("/usr/local/bin"),
                    PathBuf::from("/opt/homebrew/bin"),
                ]);
                shell = std::env::var_os("SHELL")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.is_file())
                    .or_else(|| Some(PathBuf::from("/bin/zsh")));
            }
            base.extend(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            ));
            #[cfg(windows)]
            if let Some(roaming) = std::env::var_os("APPDATA") {
                base.push(PathBuf::from(roaming).join("npm"));
            }
            Self {
                base,
                login_shell: shell,
            }
        }
    }

    pub(crate) async fn cursor_status(self) -> (Option<(String, String)>, bool) {
        let dirs = self.ordered().await;
        let options = paths::candidates(&dirs, "cursor", "");
        let search = std::env::join_paths(&dirs).unwrap_or_default();
        let mut first = None;
        for path in options.into_iter().filter(|p| executable(p)) {
            let entry = (
                path.to_string_lossy().into_owned(),
                "Cursor Agent CLI".into(),
            );
            if let Ok(Some(_)) = probe(&path, true, &search).await {
                return (Some(entry), true);
            }
            first.get_or_insert(entry);
        }
        (first, false)
    }

    // MCP status is read-only. Do not launch a client (even --version) on tab selection.
    #[cfg(windows)]
    pub(crate) async fn mcp_executable(self, command: &str, home: &Path) -> Option<PathBuf> {
        let mut dirs = self.ordered().await;
        dirs.push(home.join(".local/bin"));
        if command == "grok" {
            dirs.push(home.join(".grok/bin"));
        }
        for dir in dirs {
            let exe = dir.join(format!("{command}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
            // npm's cmd shim is not a safe argv boundary for a user-owned install path.
            if command == "codex" && dir.join("codex.cmd").is_file() {
                let arch = std::env::consts::ARCH;
                let npm = if arch == "aarch64" { "arm64" } else { "x64" };
                let native = dir.join(format!("node_modules/@openai/codex/node_modules/@openai/codex-win32-{npm}/vendor/{arch}-pc-windows-msvc"));
                for path in [native.join("bin/codex.exe"), native.join("codex/codex.exe")] {
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
        None
    }

    #[cfg(any(test, not(windows)))]
    pub(crate) async fn resolve(self, command: &str, custom: &str) -> Option<(String, String)> {
        self.inspect(command, custom).await.ok()?.0
    }

    pub(crate) async fn inspect(
        self,
        command: &str,
        custom: &str,
    ) -> Result<(Option<(String, String)>, bool), tokio::time::error::Elapsed> {
        if !KNOWN.iter().any(|entry| entry.0 == command) {
            return Ok((None, false));
        }
        let dirs = self.ordered().await;
        resolve_in(&dirs, command, custom).await
    }

    async fn ordered(self) -> Vec<PathBuf> {
        let mut ordered = vec![];
        if let Some(shell) = self.login_shell {
            // Only request the PATH needed to locate executables. Ignore unrelated shell output.
            if let Some(paths) = login_path(&shell).await {
                ordered.extend(std::env::split_paths(&paths));
            }
        }
        ordered.extend(self.base);
        #[cfg(all(unix, not(any(test, feature = "ui-tests"))))]
        if let Some(home) = dirs::home_dir() {
            ordered.extend(netcatty_domain::cli_runtime::paths::node_bins(&home));
        }
        let mut seen = std::collections::HashSet::new();
        ordered.retain(|p| p.is_absolute() && seen.insert(p.clone()));
        ordered
    }
}

async fn login_path(shell: &Path) -> Option<std::ffi::OsString> {
    let mut child = tokio::process::Command::new(shell)
        .args(["-ilc", r#"printf '\nNETCATTY_AGENT_PATH=%s\n' "$PATH""#])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let data = tokio::time::timeout(Duration::from_secs(4), async {
        let (data, status) = tokio::join!(first_bytes(stdout), child.wait());
        status.ok()?.success().then_some(data?)
    })
    .await
    .ok()??;
    let text = std::str::from_utf8(&data).ok()?;
    text.lines()
        .rev()
        .find_map(|line| line.strip_prefix("NETCATTY_AGENT_PATH="))
        .map(Into::into)
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

async fn first_bytes(reader: impl AsyncRead + Unpin) -> Option<Vec<u8>> {
    let mut out = vec![];
    reader.take(16384).read_to_end(&mut out).await.ok()?;
    Some(out)
}

fn plausible(bytes: &[u8]) -> Option<String> {
    static COLORS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());
    static VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^0-9])v?[0-9]+(?:\.[0-9]+){1,3}(?:[-+][0-9A-Za-z.-]+)?(?:$|[^0-9])")
            .unwrap()
    });
    let text = String::from_utf8_lossy(bytes);
    let clean = COLORS.replace_all(&text, "");
    let first = clean.trim().lines().next()?.trim();
    static STACK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:file|node)://|^at\s+").unwrap());
    static ERROR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:Error|TypeError|ReferenceError|SyntaxError|ERR_[A-Z_]+)\b").unwrap()
    });
    if STACK.is_match(first) || ERROR.is_match(first) {
        return None;
    }
    VERSION.is_match(first).then(|| first.to_owned())
}

fn authenticated_cursor(stdout: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return false;
    };
    let Some(start) = text.find('{') else {
        return false;
    };
    let Some(end) = text.rfind('}').filter(|end| *end >= start) else {
        return false;
    };
    serde_json::from_str::<Value>(&text[start..=end])
        .ok()
        .is_some_and(|status| {
            status["isAuthenticated"] == true || status["status"] == "authenticated"
        })
}

async fn probe(path: &Path, cursor: bool, search: &std::ffi::OsStr) -> Result<Option<String>, tokio::time::error::Elapsed> {
    let wait = Duration::from_secs(if cursor { 8 } else { 15 });
    probe_with_timeout(path, cursor, search, wait).await
}

async fn probe_with_timeout(path: &Path, cursor: bool, search: &std::ffi::OsStr, wait: Duration) -> Result<Option<String>, tokio::time::error::Elapsed> {
    tokio::time::timeout(wait, run_probe(path, cursor, search)).await
}

async fn run_probe(path: &Path, cursor: bool, search: &std::ffi::OsStr) -> Option<String> {
    let mut process = netcatty_transport::ai_managed_agents::agent_command(path).ok()?;
    #[cfg(windows)]
    process.creation_flags(0x08000000); // CREATE_NO_WINDOW
    process.env("PATH", search);
    if cursor {
        process
            .args(["status", "--format", "json"])
            .env_remove("CURSOR_API_KEY");
    } else {
        process.arg("--version");
    }
    let mut child = process
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let stderr = child.stderr.take()?;
    let (out, err, status) =
        tokio::join!(first_bytes(stdout), first_bytes(stderr), child.wait());
    let status = status.ok()?;
    let out = out?;
    if cursor {
        // Cursor can return status JSON on a nonzero exit. Only retain the login flag.
        return authenticated_cursor(&out).then(|| "Cursor Agent CLI".to_owned());
    }
    if !status.success() {
        return None;
    }
    if out.iter().all(u8::is_ascii_whitespace) {
        plausible(&err?)
    } else {
        plausible(&out)
    }
}

async fn resolve_in(
    dirs: &[PathBuf],
    command: &str,
    custom: &str,
) -> Result<(Option<(String, String)>, bool), tokio::time::error::Elapsed> {
    let mut installed = false;
    let mut timeout = None;
    let mut seen = std::collections::HashSet::new();
    let Ok(search) = std::env::join_paths(dirs) else {
        return Ok((None, false));
    };
    for path in paths::candidates(dirs, command, custom) {
        if !path.is_file() {
            continue;
        }
        installed = true;
        let real = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !executable(&path) || !seen.insert(real.clone()) {
            continue;
        }
        if command == "codebuddy" && paths::desktop_only(&real) {
            continue;
        }
        match probe(&path, command == "cursor", &search).await {
            Ok(Some(version)) => return Ok((Some((path.to_string_lossy().into_owned(), version)), true)),
            Ok(None) => {}
            Err(elapsed) => timeout = Some(elapsed),
        }
    }
    timeout.map_or(Ok((None, installed)), Err)
}

async fn scan(paths: SearchPaths, results: async_channel::Sender<(&'static str, Option<Found>)>) {
    let dirs = paths.ordered().await;
    let candidates = KNOWN.iter().map(|&(command, name, icon)| {
        let dirs = &dirs;
        let results = &results;
        async move {
            // An inconclusive timeout is not evidence of removal.
            let Ok((entry, _)) = resolve_in(dirs, command, "").await else { return };
            let found = entry.map(|(path, version)| Found {
                command, icon, version,
                name: if workbuddy(&path) { "WorkBuddy (CodeBuddy CLI)" } else { name },
                path,
            });
            let _ = results.send((command, found)).await;
        }
    });
    futures::future::join_all(candidates).await;
}

fn reconcile(rows: &mut [Value], found: &[Found]) -> bool {
    let mut changed = false;
    for row in rows {
        if !row["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("discovered_"))
        {
            continue;
        }
        let automatic = row["commandSource"] == "auto";
        if row["commandSource"] == "manual" {
            continue;
        }
        let matched = found.iter().find(|agent| {
            row["id"] == format!("discovered_{}", agent.command)
                && (automatic || row["command"] == agent.path || row["command"] == agent.command)
        });
        if let Some(agent) = matched {
            let mut next = row.clone();
            if row["commandSource"] == "auto"
                && row["id"] == format!("discovered_{}", agent.command)
            {
                next["command"] = json!(agent.path);
                if next.get("cliPath").is_some() {
                    next["cliPath"] = json!(agent.path);
                }
                if agent.command == "codebuddy"
                    && matches!(
                        row["name"].as_str(),
                        Some("CodeBuddy" | "CodeBuddy Code" | "WorkBuddy (CodeBuddy CLI)")
                    )
                {
                    next["name"] = json!(agent.name);
                }
                if agent.command != "cursor" || row["cursorAuthMode"] != "api-key" {
                    next["available"] = json!(true);
                }
            }
            agent.populate(&mut next);
            if *row != next {
                *row = next;
                changed = true;
            }
        } else if automatic
            && row["available"] != false
            && row["cursorAuthMode"] != "api-key"
            && KNOWN
                .iter()
                .any(|(key, _, _)| row["id"] == format!("discovered_{key}"))
        {
            row["available"] = json!(false);
            changed = true;
        }
    }
    changed
}

pub(crate) fn ensure(dir: &Path, refresh: bool, cx: &mut App) {
    if !cx.has_global::<Results>() {
        cx.set_global(Results::default());
    }
    let state = cx
        .global_mut::<Results>()
        .0
        .entry(dir.to_owned())
        .or_default();
    if state.running
        || (!refresh
            && state
                .updated
                .is_some_and(|at| at.elapsed() < Duration::from_secs(60)))
    {
        return;
    }
    state.running = true;
    let key = dir.to_owned();
    let dirs = SearchPaths::current(cx);
    let (tx, rx) = async_channel::bounded(KNOWN.len());
    let task = crate::tokio_bridge::TokioRuntime::handle(cx).spawn(scan(dirs, tx));
    cx.spawn(async move |cx| {
        let publish = |batch: Vec<(&str, Option<Found>)>, cx: &mut App| {
            let completed = |name: &str| batch.iter().any(|(command, _)| *command == name);
            let Some(scan) = cx.global_mut::<Results>().0.get_mut(&key) else { return };
            scan.rows.retain(|row| !completed(row.command));
            scan.rows.extend(batch.iter().filter_map(|(_, found)| found.clone()));
            scan.rows.sort_by_key(|row| KNOWN.iter().position(|entry| entry.0 == row.command));
            let found = scan.rows.clone();
            // Only completed probes can invalidate their own managed row.
            let reconcile = |rows: &mut [Value], found: &[Found]| {
                let mut changed = false;
                for row in rows {
                    if row["id"].as_str().and_then(|id| id.strip_prefix("discovered_")).is_some_and(completed) {
                        changed |= reconcile(std::slice::from_mut(row), found);
                    }
                }
                changed
            };
            if let Ok(mut settings) = SettingsRuntime::open_in_dir(key.clone()) {
                let mut preview = settings
                    .settings()
                    .ai
                    .extras
                    .get("externalAgents")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if reconcile(&mut preview, &found) {
                    let mut checked = Vec::new();
                    let saved = settings.update_settings(|s| {
                        if let Some(rows) =
                            s.ai.extras
                                .get_mut("externalAgents")
                                .and_then(Value::as_array_mut)
                        {
                            for row in rows {
                                if reconcile(std::slice::from_mut(row), &found) && row["commandSource"] == "auto" {
                                    checked.push(row.clone());
                                }
                            }
                        }
                    });
                    if saved.is_ok() {
                        for row in checked {
                            netcatty_domain::FileVaultStore::record_agent_probe(&key, &row);
                        }
                    }
                }
            }
            cx.refresh_windows();
        };
        while let Ok(first) = rx.recv().await {
            let mut batch = vec![first];
            while let Ok(item) = rx.try_recv() {
                batch.push(item);
            }
            let _ = cx.update(|cx| publish(batch, cx));
        }
        let finished = task.await.is_ok();
        let _ = cx.update(|cx| {
            if let Some(scan) = cx.global_mut::<Results>().0.get_mut(&key) {
                scan.running = false;
                scan.updated = finished.then(Instant::now);
            }
            cx.refresh_windows();
        });
    })
    .detach();
}

fn enable(dir: &Path, agent: &Found) -> Result<String, String> {
    let mut settings = SettingsRuntime::open_in_dir(dir.to_owned()).map_err(|e| e.to_string())?;
    let mut selected = None;
    settings
        .update_settings(|s| {
            let entry =
                s.ai.extras
                    .entry("externalAgents".to_string())
                    .or_insert_with(|| json!([]));
            let Some(rows) = entry.as_array_mut() else {
                return;
            };
            // Another window may have configured or disabled this agent since the scan.
            if rows.iter().any(|old| agent.matches(old)) {
                return;
            }
            let row = agent.create();
            selected = row["id"].as_str().map(str::to_owned);
            rows.push(row);
        })
        .map_err(|e| e.to_string())?;
    let id = selected.ok_or_else(|| "Assistant configuration changed.".to_owned())?;
    netcatty_domain::FileVaultStore::record_agent_probe(dir, &agent.create());
    Ok(id)
}

pub(super) fn set_enabled(dir: &Path, id: &str, on: bool) -> Result<(), String> {
    let mut settings = SettingsRuntime::open_in_dir(dir.to_owned()).map_err(|e| e.to_string())?;
    settings
        .update_settings(|s| {
            if let Some(rows) =
                s.ai.extras
                    .get_mut("externalAgents")
                    .and_then(Value::as_array_mut)
            {
                if let Some(row) = rows.iter_mut().find(|row| row["id"] == id) {
                    row["enabled"] = json!(on);
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn section(
    rt: &Arc<Mutex<LiveAiPanelRuntime>>,
    current: AiAgentKind,
    labels: netcatty_ui::i18n::Messages,
    t: UiTokens,
    dispatch: SidePanelDispatcher,
    cx: &App,
) -> Option<AnyElement> {
    let state = rt.lock();
    let dir = state.settings_dir.as_ref()?.clone();
    let scan = cx.try_global::<Results>()?.0.get(&dir)?;
    let rows: Vec<_> = scan
        .rows
        .iter()
        .filter(|a| !state.external_agent_info.iter().any(|e| a.matches(e)))
        .cloned()
        .collect();
    if rows.is_empty() {
        return None;
    }

    let running = scan.running;
    let rescan_dir = dir.clone();
    let refresh_icon = Icon::new(IconName::RefreshCw).size(px(10.));
    let refresh_icon = if running {
        refresh_icon
            .with_animation(
                "ai-agent-rescan-turn",
                Animation::new(Duration::from_secs(1)).repeat(),
                |icon, p| icon.rotate(percentage(p)),
            )
            .into_any_element()
    } else {
        refresh_icon.into_any_element()
    };
    let mut column = div()
        .flex()
        .flex_col()
        .child(div().my(px(4.)).h(px(1.)).bg(t.border.alpha(0.50)))
        .child(
            div()
                .px(px(12.))
                .py(px(6.))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.muted_foreground.alpha(0.52))
                .child(labels.text("ai.chat.detectedOnMachine"))
                .child(
                    div()
                        .id("ai-agent-rescan")
                        .role(Role::Button)
                        .aria_label(labels.text("ai.chat.rescan"))
                        .text_color(t.muted_foreground.alpha(0.4))
                        .when(running, |s| s.opacity(0.5))
                        .when(!running, |s| {
                            s.debug_selector(|| "ai-agent-rescan".into())
                                .focusable()
                                .tab_index(0)
                                .cursor_pointer()
                                .hover(move |s| s.text_color(t.muted_foreground.alpha(0.7)))
                                .on_click(move |_, _, cx| {
                                    ensure(&rescan_dir, true, cx);
                                    cx.refresh_windows();
                                })
                        })
                        .tooltip(move |w, cx| {
                            netcatty_ui::controls::text_tooltip(
                                labels.text("ai.chat.rescan"),
                            )
                            .build(w, cx)
                        })
                        .child(refresh_icon),
                ),
        );
    for agent in rows {
        let key = format!("ai-agent-enable-{}", agent.command);
        let rt = rt.clone();
        let dispatch = dispatch.clone();
        let dir = dir.clone();
        let tip = labels.format("ai.chat.enableAgent", &[("name", agent.name)]);
        column = column.child(
            div()
                .h(px(36.))
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .child(netcatty_ui::agent_icon::plain(
                    netcatty_domain::agent_icon::resolve(
                        agent.command,
                        agent.name,
                        agent.command,
                        agent.icon,
                        false,
                    ),
                    14.,
                    t.foreground.alpha(0.78),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(t.foreground.alpha(0.86))
                                .child(agent.name),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(10.))
                                .text_color(t.muted_foreground.alpha(0.40))
                                .child(agent.version.clone()),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(key.clone()))
                        .debug_selector(move || key.clone())
                        .focusable()
                        .tab_index(0)
                        .role(Role::Button)
                        .aria_label(labels.format("ai.chat.enableAgent", &[("name", agent.name)]))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .rounded(px(6.))
                        .px(px(8.))
                        .py(px(2.))
                        .text_color(t.primary.alpha(0.80))
                        .hover(move |s| s.bg(t.primary.alpha(0.10)).text_color(t.primary))
                        .tooltip(move |w, cx| {
                            netcatty_ui::controls::text_tooltip(tip.clone()).build(w, cx)
                        })
                        .on_click(move |_, w, cx| {
                            match enable(&dir, &agent) {
                                Ok(id) => {
                                    let mut panel = rt.lock();
                                    panel.show_blank_chat(current);
                                    panel.selected_agent_id = Some(id);
                                    panel.settings_mtime = None;
                                    drop(panel);
                                    dispatch(
                                        SidePanelAction::AiSelectAgent(
                                            if agent.command == "claude" {
                                                AiAgentKind::Claude
                                            } else {
                                                AiAgentKind::Codex
                                            },
                                        ),
                                        w,
                                        cx,
                                    );
                                }
                                Err(error) => {
                                    rt.lock().panel_command_note = Some(error);
                                }
                            }
                            cx.refresh_windows();
                        })
                        .child(Icon::new(IconName::Plus).size(px(12.))),
                ),
        );
    }
    Some(column.into_any_element())
}

#[cfg(test)]
#[path = "agent_discovery_tests.rs"]
mod tests;
