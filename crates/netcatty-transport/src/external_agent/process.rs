use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Child;
use tokio::time::timeout;

/// Mirror of Electron `electron/bridges/aiBridge/sdk/env.cjs` `DANGEROUS_ENV_KEYS`:
/// env var names that can be used for code injection into a child process.
const DANGEROUS_ENV_KEYS: &[&str] = &[
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "DYLD_INSERT_LIBRARIES",
    "DYLD_LIBRARY_PATH",
    "DYLD_FRAMEWORK_PATH",
    "NODE_OPTIONS",
    "ELECTRON_RUN_AS_NODE",
    "PYTHONPATH",
    "RUBYLIB",
    "PERL5LIB",
    "BASH_ENV",
    "ENV",
    "CDPATH",
    "PROMPT_COMMAND",
];

pub(crate) fn is_dangerous_env_key(key: &str) -> bool {
    let normalized = key.to_ascii_uppercase();
    DANGEROUS_ENV_KEYS.contains(&normalized.as_str()) || normalized.starts_with("BASH_FUNC_")
}

pub(crate) fn build_sanitized_env<I>(base: I, extra: &[(String, String)]) -> Vec<(String, String)>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut env = BTreeMap::new();
    for (k, v) in base {
        if !is_dangerous_env_key(&k) && !k.eq_ignore_ascii_case("CURSOR_API_KEY") {
            env.insert(k, v);
        }
    }
    for (k, v) in extra {
        if !is_dangerous_env_key(k) {
            env.insert(k.clone(), v.clone());
        }
    }
    env.into_iter().collect()
}

pub(super) struct Process(pub(super) Child);

impl Process {
    #[cfg(unix)]
    fn signal_group(&self, signal: i32) {
        if let Some(pid) = self.0.id() {
            unsafe {
                libc::kill(-(pid as i32), signal);
            }
        }
    }

    pub(super) fn spawn(
        command: &str,
        args: &[impl AsRef<std::ffi::OsStr>],
        cwd: &Path,
    ) -> Result<Self, String> {
        Self::spawn_with_env(command, args, cwd, &[])
    }

    pub(super) fn spawn_with_env(
        command: &str,
        args: &[impl AsRef<std::ffi::OsStr>],
        cwd: &Path,
        extra_env: &[(String, String)],
    ) -> Result<Self, String> {
        Self::spawn_io(command, args, cwd, extra_env, Stdio::null(), None)
    }

    pub(super) fn spawn_probe(
        command: &str,
        args: &[impl AsRef<std::ffi::OsStr>],
        cwd: &Path,
    ) -> Result<Self, String> {
        Self::spawn_io(command, args, cwd, &[], Stdio::piped(), None)
    }

    pub(super) fn spawn_headless(
        command: &str,
        args: &[String],
        cwd: &Path,
        mcp: Option<(u16, &str)>,
    ) -> Result<Self, String> {
        Self::spawn_io(command, args, cwd, &[], Stdio::piped(), mcp)
    }

    fn spawn_io(
        command: &str,
        args: &[impl AsRef<std::ffi::OsStr>],
        cwd: &Path,
        extra_env: &[(String, String)],
        stderr: Stdio,
        mcp: Option<(u16, &str)>,
    ) -> Result<Self, String> {
        let env = build_sanitized_env(std::env::vars(), extra_env);
        let mut cmd =
            crate::ai_managed_agents::agent_command(command).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .kill_on_drop(true);
        // Finder does not inherit login-shell PATH. Restrict the fallback to
        // Node launchers so other agents keep their original child environment.
        #[cfg(unix)]
        if let Some(path) = node_launcher_path(Path::new(command)) {
            cmd.env("PATH", path);
        }
        #[cfg(unix)]
        cmd.process_group(0);
        crate::external_mcp_loopback::skills::configure_child(&mut cmd);
        // Older npm Codex wrappers put their bundled rg first on PATH. Apply
        // this after skills so its launcher stays on the child PATH too.
        #[cfg(windows)]
        if Path::new(command).ends_with("@openai/codex/bin/codex.js")
            && Path::new(cmd.as_std().get_program()).ends_with("codex/codex.exe")
        {
            let exe = Path::new(cmd.as_std().get_program());
            let tools = exe.parent().unwrap().parent().unwrap().join("path");
            if tools.is_dir() {
                let path = cmd
                    .as_std()
                    .get_envs()
                    .find(|(k, _)| k.eq_ignore_ascii_case(std::ffi::OsStr::new("PATH")))
                    .and_then(|(_, v)| v)
                    .unwrap_or_default();
                let existing = std::env::split_paths(path).filter(|p| !p.as_os_str().is_empty());
                let updated = std::env::join_paths(std::iter::once(tools).chain(existing))
                    .map_err(|e| e.to_string())?;
                cmd.env("PATH", updated);
            }
        }
        // Only an explicit, live loopback endpoint may replace the
        // inherited variables cleared above. Never store its token on disk.
        if let Some((port, token)) = mcp {
            cmd.env("NETCATTY_MCP_PORT", port.to_string())
                .env("NETCATTY_MCP_BEARER_TOKEN", token);
        }
        cmd.spawn()
            .map(Self)
            .map_err(|e| format!("failed to start external agent: {e}"))
    }

    pub(super) fn interrupt(&mut self) {
        #[cfg(unix)]
        self.signal_group(libc::SIGTERM);
        #[cfg(not(unix))]
        let _ = self.0.start_kill();
    }

    pub(super) async fn stop(&mut self, cancelled: bool) {
        #[cfg(unix)]
        let group = self.0.id();
        let grace = Duration::from_millis(if cancelled { 1500 } else { 500 });
        if timeout(grace, self.0.wait()).await.is_err() {
            #[cfg(unix)]
            self.signal_group(libc::SIGTERM);
            if timeout(Duration::from_millis(200), self.0.wait())
                .await
                .is_err()
            {
                let _ = self.0.kill().await;
            }
        }
        #[cfg(unix)]
        if let Some(pid) = group {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(unix)]
        self.signal_group(libc::SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn npm_codex_turn_keeps_bundled_tools_before_system_path() {
        let exe = std::env::current_exe().unwrap();
        if exe.ends_with("codex/codex.exe") {
            std::fs::write("child-path", std::env::var("PATH").unwrap()).unwrap();
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("npm prefix/node_modules/@openai/codex");
        let entry = package.join("bin/codex.js");
        let target = if cfg!(target_arch = "aarch64") {
            "aarch64-pc-windows-msvc"
        } else {
            "x86_64-pc-windows-msvc"
        };
        let vendor = package.join("vendor").join(target);
        let tools = vendor.join("path");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::create_dir_all(vendor.join("codex")).unwrap();
        std::fs::copy(exe, vendor.join("codex/codex.exe")).unwrap();
        let output = dir.path().join("child-path");
        let mut child = Process::spawn(
            entry.to_str().unwrap(),
            &["npm_codex_turn_keeps_bundled_tools_before_system_path"],
            dir.path(),
        )
        .unwrap();
        assert!(child.0.wait().await.unwrap().success());
        let path = std::fs::read_to_string(output).unwrap();
        let mut dirs = std::env::split_paths(&path);
        assert_eq!(dirs.next().unwrap(), tools);
        assert!(
            dirs.eq(std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .filter(|p| !p.as_os_str().is_empty()))
        );
    }

    #[test]
    fn sanitized_env_strips_dangerous_keys_and_preserves_safe_vars() {
        assert!(
            build_sanitized_env([("CURSOR_API_KEY".to_owned(), "fixture".to_owned())], &[])
                .is_empty()
        );
        let base = vec![
            ("PATH".to_owned(), "/usr/local/bin:/usr/bin".to_owned()),
            ("HOME".to_owned(), "/home/tester".to_owned()),
            ("OPENAI_API_KEY".to_owned(), "sk-base".to_owned()),
            ("LD_PRELOAD".to_owned(), "/tmp/evil.so".to_owned()),
            (
                "dyld_insert_libraries".to_owned(),
                "/tmp/evil.dylib".to_owned(),
            ),
            (
                "NODE_OPTIONS".to_owned(),
                "--require /tmp/evil.js".to_owned(),
            ),
            ("BASH_FUNC_myfn%%".to_owned(), "() { evil; }".to_owned()),
            ("PYTHONPATH".to_owned(), "/tmp/py".to_owned()),
        ];
        let extra = vec![
            ("OPENAI_API_KEY".to_owned(), "sk-override".to_owned()),
            ("ANTHROPIC_API_KEY".to_owned(), "sk-ant".to_owned()),
            ("PROMPT_COMMAND".to_owned(), "evil".to_owned()),
            ("BASH_ENV".to_owned(), "/tmp/rc".to_owned()),
        ];
        let env: BTreeMap<String, String> = build_sanitized_env(base, &extra).into_iter().collect();
        assert_eq!(
            env.get("PATH").map(String::as_str),
            Some("/usr/local/bin:/usr/bin")
        );
        assert_eq!(env.get("HOME").map(String::as_str), Some("/home/tester"));
        assert_eq!(
            env.get("OPENAI_API_KEY").map(String::as_str),
            Some("sk-override")
        );
        assert_eq!(
            env.get("ANTHROPIC_API_KEY").map(String::as_str),
            Some("sk-ant")
        );
        assert!(!env.contains_key("LD_PRELOAD"));
        assert!(!env.contains_key("dyld_insert_libraries"));
        assert!(!env.contains_key("NODE_OPTIONS"));
        assert!(!env.contains_key("BASH_FUNC_myfn%%"));
        assert!(!env.contains_key("PYTHONPATH"));
        assert!(!env.contains_key("PROMPT_COMMAND"));
        assert!(!env.contains_key("BASH_ENV"));
    }
}

#[cfg(unix)]
fn node_launcher_path(command: &Path) -> Option<std::ffi::OsString> {
    use std::io::Read;
    if !command.is_absolute() || !command.is_file() {
        return None;
    }
    let mut header = [0u8; 20];
    let n = std::fs::File::open(command).ok()?.read(&mut header).ok()?;
    if !header[..n].starts_with(b"#!/usr/bin/env node") {
        return None;
    }
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut paths: Vec<_> = std::env::split_paths(&current)
        .filter(|p| p.is_absolute())
        .collect();
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())?;
    paths.extend(netcatty_domain::cli_runtime::paths::node_bins(&home));
    std::env::join_paths(paths).ok()
}
