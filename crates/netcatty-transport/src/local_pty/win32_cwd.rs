use super::{Arc, LocalPtyTransport, Mutex, Ordering};
use uuid::Uuid;

#[cfg(windows)]
mod git_bash;
#[cfg(windows)]
pub(super) use git_bash::GitBash;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Win32Cwd {
    session: String,
    generation: Uuid,
    version: u64,
    path: String,
}

impl Win32Cwd {
    pub fn cwd(&self) -> &str {
        &self.path
    }
}

impl LocalPtyTransport {
    #[cfg(windows)]
    pub async fn completion_cwd(&self, session: &str) -> Option<String> {
        if self.session_id != session || self.closed.load(Ordering::Acquire) {
            return None;
        }
        if let Some(bash) = &self.git_bash {
            let path = bash.cwd(self.child_pid?).await?;
            return (!self.closed.load(Ordering::Acquire) && self.child.lock().as_mut()?.try_wait().ok()?.is_none())
                .then_some(path);
        }
        let source = self.directory.as_ref()?;
        let state = source.state.lock();
        if state.stopped || source.task.is_finished() { return None; }
        state.completion.clone()
    }

    pub fn has_directory_source(&self) -> bool {
        self.directory.as_ref().is_some_and(|source| !source.task.is_finished())
            && !self.closed.load(Ordering::Acquire)
    }

    pub fn win32_cwd(&self, session_id: &str) -> Option<Win32Cwd> {
        let source = self.directory.as_ref()?;
        let state = source.state.lock();
        if self.session_id != session_id
            || state.stopped
            || self.closed.load(Ordering::Acquire)
            || source.task.is_finished()
        {
            return None;
        }
        state.current.clone()
    }

    pub fn win32_cwd_is_current(&self, session_id: &str, snapshot: &Win32Cwd) -> bool {
        self.win32_cwd(session_id).as_ref() == Some(snapshot)
    }
}

pub(super) struct Source {
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl Source {
    pub(super) fn invalidate(&self, data: &[u8]) {
        let mut state = self.state.lock();
        state.input += 1;
        state.current = None;
        // Typing a partial word must not invalidate the prompt's listing base.
        // Control input can execute a command; wait for the next authenticated prompt.
        if data.iter().any(|b| b.is_ascii_control()) { state.completion = None; }
    }
    pub(super) fn stop(&self) {
        self.state.lock().stopped = true;
        self.task.abort();
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct State {
    stopped: bool,
    input: u64,
    current: Option<Win32Cwd>,
    completion: Option<String>,
}

#[cfg(any(windows, test))]
fn valid(path: &str) -> bool {
    matches!(path.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
        && path.len() <= 8192
        && !path.chars().any(char::is_control)
        && (path.len() == 3
            || path[3..].split('\\').all(|part| {
                !part.is_empty()
                    && !part.ends_with(['.', ' '])
                    && !part.contains(['/', ':', '*', '?', '"', '<', '>', '|'])
            }))
}

#[cfg(windows)]
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

#[cfg(windows)]
pub(super) fn prepare(program: &str, cmd: &mut super::CommandBuilder) -> Option<NamedPipeServer> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let name = std::path::Path::new(program).file_name()?.to_str()?;
    if !["pwsh.exe", "powershell.exe"]
        .iter()
        .any(|s| name.eq_ignore_ascii_case(s))
    {
        return None;
    }
    tokio::runtime::Handle::try_current().ok()?;
    let id = Uuid::new_v4().to_string();
    let pipe = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(format!(r"\\.\pipe\{id}"))
        .ok()?;
    let script = include_str!("prompt.ps1").replace("PIPE_ID", &id);
    let bytes: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    cmd.arg("-NoExit");
    cmd.arg("-EncodedCommand");
    cmd.arg(STANDARD.encode(bytes));
    Some(pipe)
}

#[cfg(windows)]
pub(super) fn start(mut pipe: NamedPipeServer, pid: u32, session: String) -> Source {
    use std::os::windows::io::AsRawHandle;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetNamedPipeClientProcessId(pipe: std::os::windows::io::RawHandle, pid: *mut u32)
            -> i32;
    }
    let state = Arc::new(Mutex::new(State::default()));
    let reports = state.clone();
    let task = tokio::spawn(async move {
        if pipe.connect().await.is_err() {
            return;
        }
        let mut peer = 0;
        // SAFETY: pipe owns the connected handle and peer is writable for the call.
        if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut peer) } == 0
            || peer != pid
        {
            return;
        }
        let generation = Uuid::new_v4();
        for version in 1u64.. {
            if pipe.read_u64_le().await.ok() != Some(version) {
                return;
            }
            let input = {
                let mut state = reports.lock();
                state.current = None;
                state.completion = None;
                state.input
            };
            // Ask the shell to sample PWD only after capturing this input revision.
            if pipe.write_u8(1).await.is_err() {
                return;
            }
            let Ok(size) = pipe.read_u32_le().await else {
                return;
            };
            if size > 8192 {
                return;
            }
            let mut bytes = vec![0; size as usize];
            if pipe.read_exact(&mut bytes).await.is_err() {
                return;
            }
            let Ok(path) = String::from_utf8(bytes) else {
                return;
            };
            let mut state = reports.lock();
            if state.input == input && valid(&path) {
                state.completion = Some(path.clone());
                state.current = Some(Win32Cwd {
                    session: session.clone(),
                    generation,
                    version,
                    path,
                });
            }
        }
    });
    Source { state, task }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    #[ignore = "requires Windows ConPTY and Windows PowerShell"]
    async fn win32_cwd_conpty() {
        use super::{LocalPtyTransport, Win32Cwd};
        use crate::{traits::TerminalTransport, types::LocalPtyConfig};
        use tokio::time::{sleep, timeout, Duration};

        async fn report(pty: &LocalPtyTransport) -> Win32Cwd {
            // portable-pty starts ConPTY with INHERIT_CURSOR. This headless fixture
            // has no terminal engine to answer its initial cursor-position query.
            let events = pty.events();
            let mut pending = Vec::new();
            timeout(Duration::from_secs(15), async {
                loop {
                    while let Ok(event) = events.try_recv() {
                        if let crate::types::TransportEvent::Output(bytes) = event {
                            pending.extend_from_slice(&bytes);
                            if pending.windows(4).any(|w| w == b"\x1b[6n") {
                                pty.write("\x1b[1;1R".into()).await.unwrap();
                                pending.clear();
                            }
                            pending.drain(..pending.len().saturating_sub(3));
                        }
                    }
                    if let Some(snapshot) = pty.win32_cwd("fixture") {
                        return snapshot;
                    }
                    sleep(Duration::from_millis(25)).await;
                }
            })
            .await
            .expect("no PowerShell prompt report")
        }

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let child = root.join("Lab A");
        std::fs::create_dir(&child).unwrap();
        let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let launch = || {
            LocalPtyTransport::spawn_local_session(LocalPtyConfig {
                session_id: "fixture".into(),
                program: Some(shell.display().to_string()),
                args: vec!["-NoProfile".into()],
                cwd: Some(root.to_owned()),
                env: [
                    "HOME",
                    "USERPROFILE",
                    "APPDATA",
                    "LOCALAPPDATA",
                    "TMP",
                    "TEMP",
                    "XDG_CONFIG_HOME",
                ]
                .into_iter()
                .map(|key| (key.into(), root.display().to_string()))
                .chain(std::iter::once((
                    "PSModuleAnalysisCachePath".into(),
                    root.join("ModuleAnalysisCache").display().to_string(),
                )))
                .collect(),
                ..Default::default()
            })
            .unwrap()
        };
        let pty = launch();
        let initial = report(&pty).await;
        assert_eq!(std::path::Path::new(initial.cwd()), root);
        assert!(pty.win32_cwd("other").is_none());
        pty.write("Set-Location -LiteralPath 'Lab A'".into())
            .await
            .unwrap();
        assert!(!pty.win32_cwd_is_current("fixture", &initial));
        pty.write("\r".into()).await.unwrap();
        let moved = report(&pty).await;
        assert_eq!(std::path::Path::new(moved.cwd()), child);
        assert!(moved.version > initial.version);
        pty.write("[Console]::Write(([char]27).ToString()+']7;file:///Z:/fake'+[char]7)\r".into())
            .await
            .unwrap();
        let same = report(&pty).await;
        assert_eq!(same.cwd(), moved.cwd());
        assert!(!pty.win32_cwd_is_current("fixture", &moved));
        pty.close().await.unwrap();
        assert!(pty.win32_cwd("fixture").is_none());
        drop(pty);
        let next = launch();
        assert_eq!(report(&next).await.cwd(), initial.cwd());
        assert!(!next.win32_cwd_is_current("fixture", &initial));
        next.close().await.unwrap();
    }

    #[test]
    fn win32_cwd_drive_paths_only() {
        for path in [r"D:\", r"C:\Lab A\子目录"] {
            assert!(super::valid(path));
        }
        for path in [
            "/C:/Lab",
            r"C:foo",
            r"\\host\share",
            r"C:\..\x",
            r"C:\x:y",
            "D:\\a\n",
            r"C:\a/child",
        ] {
            assert!(!super::valid(path));
        }
    }
}
