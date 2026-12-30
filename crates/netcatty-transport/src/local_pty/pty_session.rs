use super::*;

pub(super) const EVENT_CHANNEL_CAPACITY: usize = 512;
pub(super) const WRITE_CHANNEL_CAPACITY: usize = 256;

pub(super) enum PtyWriteCmd {
    Data(Bytes),
    Interrupt,
    Close,
}

/// Real local shell PTY transport backed by `portable-pty 0.9`.
pub struct LocalPtyTransport {
    pub(super) session_id: String,
    pub(super) events_rx: async_channel::Receiver<TransportEvent>,
    pub(super) events_tx: async_channel::Sender<TransportEvent>,
    pub(super) write_tx: crossbeam_like::PriorityWriter,
    pub(super) master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    pub(super) child: Arc<Mutex<Option<Box<dyn Child + Send + Sync>>>>,
    pub(super) child_pid: Option<u32>,
    #[cfg(windows)]
    pub(super) git_bash: Option<win32_cwd::GitBash>,
    pub(super) directory: Option<Arc<win32_cwd::Source>>,
    pub(super) closed: Arc<AtomicBool>,
}

/// Small priority-aware writer channel ensuring urgent `0x03` Ctrl+C interrupts
/// bypass queued normal writes under high-throughput output or input floods.
mod crossbeam_like {
    use std::collections::VecDeque;
    use std::sync::{Arc, Condvar, Mutex};

    use super::super::PtyWriteCmd;

    struct Inner {
        urgent: VecDeque<PtyWriteCmd>,
        normal: VecDeque<PtyWriteCmd>,
        closed: bool,
        capacity: usize,
    }

    #[derive(Clone)]
    pub struct PriorityWriter {
        inner: Arc<(Mutex<Inner>, Condvar)>,
    }

    impl PriorityWriter {
        pub fn new(capacity: usize) -> Self {
            Self {
                inner: Arc::new((
                    Mutex::new(Inner {
                        urgent: VecDeque::new(),
                        normal: VecDeque::new(),
                        closed: false,
                        capacity,
                    }),
                    Condvar::new(),
                )),
            }
        }

        pub fn send_normal(&self, cmd: PtyWriteCmd) -> bool {
            let (lock, cv) = &*self.inner;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.closed {
                return false;
            }
            if guard.normal.len() >= guard.capacity {
                guard.normal.pop_front();
            }
            guard.normal.push_back(cmd);
            cv.notify_one();
            true
        }

        pub fn send_urgent(&self, cmd: PtyWriteCmd) -> bool {
            let (lock, cv) = &*self.inner;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.closed {
                return false;
            }
            // Drop queued normal writes when interrupting so Ctrl+C lands immediately.
            if matches!(cmd, PtyWriteCmd::Interrupt) {
                guard.normal.clear();
            }
            guard.urgent.push_back(cmd);
            cv.notify_one();
            true
        }

        pub fn close(&self) {
            let (lock, cv) = &*self.inner;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            guard.urgent.push_back(PtyWriteCmd::Close);
            cv.notify_all();
        }

        pub fn recv(&self) -> Option<PtyWriteCmd> {
            let (lock, cv) = &*self.inner;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(cmd) = guard.urgent.pop_front() {
                    return Some(cmd);
                }
                if let Some(cmd) = guard.normal.pop_front() {
                    return Some(cmd);
                }
                if guard.closed {
                    return None;
                }
                guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

impl LocalPtyTransport {
    /// The desktop local-session bridge sets these capabilities after merging the
    /// caller's environment. Mosh and ET use the general PTY launcher below.
    pub fn spawn_local_session(mut config: LocalPtyConfig) -> Result<Self, TransportError> {
        let term = if config.term.is_empty() {
            "xterm-256color".to_string()
        } else {
            config.term.clone()
        };
        config.env.extend([
            ("TERM".into(), term),
            ("COLORTERM".into(), "truecolor".into()),
        ]);
        Self::launch(config, true, std::thread::Builder::new())
    }

    /// Spawn a real OS PTY session using `portable-pty`.
    pub fn spawn(config: LocalPtyConfig) -> Result<Self, TransportError> {
        Self::launch(config, false, std::thread::Builder::new())
    }

    pub(super) fn launch(
        config: LocalPtyConfig,
        local: bool,
        reader_thread: std::thread::Builder,
    ) -> Result<Self, TransportError> {
        let pty_system = native_pty_system();
        let size = PtySize {
            rows: config.rows.max(1),
            cols: config.cols.max(1),
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty_system
            .openpty(size)
            .map_err(|e| TransportError::Connect(format!("failed to open PTY: {e}")))?;

        let (program, args) = resolve_shell_program(&config);
        let mut cmd = CommandBuilder::new(&program);
        for arg in &args {
            cmd.arg(arg);
        }
        #[cfg(windows)]
        let pipe = if local && config.startup_command.is_none()
            && (args.is_empty() || matches!(args.as_slice(), [arg] if arg.eq_ignore_ascii_case("-NoProfile")))
        {
            win32_cwd::prepare(&program, &mut cmd)
        } else {
            None
        };

        // The launcher falls back to the application's home. portable-pty's
        // own fallback would use the child environment supplied by the host.
        if let Some(cwd) = config.cwd.as_deref().filter(|path| path.is_dir()) {
            cmd.cwd(cwd);
        } else if let Some(home) = dirs::home_dir() {
            cmd.cwd(home);
        }

        if local {
            for leaked in ["ARGV0", "APPIMAGE", "APPDIR", "OWD", "ELECTRON_RUN_AS_NODE"] {
                cmd.env_remove(leaked);
            }
        }

        cmd.env(
            "TERM",
            if config.term.is_empty() {
                "xterm-256color"
            } else {
                &config.term
            },
        );
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "Netcatty");
        for (k, v) in &config.env {
            cmd.env(k, v);
        }
        if local {
            apply_locale_defaults_to_cmd(&mut cmd, &config.env);
        }

        // Acquire both handles before there is a child to reap on failure.
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| TransportError::Io(format!("failed to clone PTY reader: {e}")))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|e| TransportError::Io(format!("failed to take PTY writer: {e}")))?;

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| TransportError::Connect(format!("failed to spawn '{program}': {e}")))?;
        drop(pair.slave);

        // Either worker can fail to start. Let Drop wake the writer and reap
        // the child on those paths, just as it does for a running session.
        let child_pid = child.process_id();
        let (events_tx, events_rx) = async_channel::bounded(EVENT_CHANNEL_CAPACITY);
        let transport = Self {
            #[cfg(windows)]
            directory: pipe.zip(child_pid).map(|(pipe, pid)| {
                Arc::new(win32_cwd::start(pipe, pid, config.session_id.clone()))
            }),
            #[cfg(not(windows))]
            directory: None,
            #[cfg(windows)]
            git_bash: if local { win32_cwd::GitBash::for_program(&program) } else { None },
            session_id: config.session_id,
            events_rx,
            events_tx,
            write_tx: crossbeam_like::PriorityWriter::new(WRITE_CHANNEL_CAPACITY),
            master: Arc::new(Mutex::new(Some(pair.master))),
            child: Arc::new(Mutex::new(Some(child))),
            child_pid,
            closed: Arc::new(AtomicBool::new(false)),
        };

        // Dedicated blocking writer thread with priority Ctrl+C channel.
        let writer_queue = transport.write_tx.clone();
        let closed_w = Arc::clone(&transport.closed);
        std::thread::Builder::new()
            .name(format!("netcatty-pty-w-{}", transport.session_id))
            .spawn(move || {
                while let Some(cmd) = writer_queue.recv() {
                    match cmd {
                        PtyWriteCmd::Data(bytes) => {
                            if writer.write_all(&bytes).is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                        PtyWriteCmd::Interrupt => {
                            if writer.write_all(&[0x03]).is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                        PtyWriteCmd::Close => break,
                    }
                    if closed_w.load(Ordering::Relaxed) {
                        break;
                    }
                }
            })
            .map_err(|e| TransportError::Io(format!("failed to spawn PTY writer thread: {e}")))?;

        // Dedicated blocking reader thread streaming bytes into bounded channel.
        let events_tx_r = transport.events_tx.clone();
        let _ = events_tx_r.try_send(TransportEvent::Status(SessionStatus::Connected));
        let closed_r = Arc::clone(&transport.closed);
        let child_for_exit = Arc::clone(&transport.child);
        let reports = transport.directory.as_ref().map(Arc::downgrade);
        reader_thread
            .name(format!("netcatty-pty-r-{}", transport.session_id))
            .spawn(move || {
                let mut buf = [0u8; 16_384];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let chunk = Bytes::copy_from_slice(&buf[..n]);
                            if events_tx_r.send_blocking(TransportEvent::Output(chunk)).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            if !closed_r.load(Ordering::Relaxed) {
                                // macOS returns EIO when slave PTY closes cleanly.
                                if err.raw_os_error() != Some(5) {
                                    let _ = events_tx_r
                                        .send_blocking(TransportEvent::Error(err.to_string()));
                                }
                            }
                            break;
                        }
                    }
                }

                if let Some(source) = reports.and_then(|weak| weak.upgrade()) {
                    source.stop();
                }
                let exit_code = child_for_exit
                    .lock()
                    .as_mut()
                    .and_then(|c| c.try_wait().ok().flatten().or_else(|| c.wait().ok()))
                    .map(|status| status.exit_code() as i32);

                let _ = events_tx_r.send_blocking(TransportEvent::Exited(netcatty_domain::session_exit::SessionExit::Exited(exit_code)));
                let _ = events_tx_r
                    .send_blocking(TransportEvent::Status(SessionStatus::Disconnected));
            })
            .map_err(|e| TransportError::Io(format!("failed to spawn PTY reader thread: {e}")))?;

        if let Some(command)=config.startup_command.filter(|cmd|!cmd.trim().is_empty()){
            transport.write_tx.send_normal(PtyWriteCmd::Data(Bytes::from(format!("{command}\r"))));
        }
        Ok(transport)
    }

    #[cfg(unix)]
    pub(crate) fn console_is_raw(&self) -> bool {
        let master = self.master.lock();
        let Some(term) = master.as_ref().and_then(|pty| pty.get_termios()) else {
            return false;
        };
        term.local_flags.bits() & (libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN) == 0
            && term.output_flags.bits() & libc::OPOST == 0
    }

    /// Replay bytes consumed while checking an external client's handshake before new output.
    pub(crate) fn prepend_output(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty(){return;}
        let previous=self.events_rx.clone();
        let (tx,rx)=async_channel::bounded(EVENT_CHANNEL_CAPACITY);
        self.events_rx=rx;
        tx.try_send(TransportEvent::Output(Bytes::from(bytes))).expect("empty relay");
        tokio::spawn(async move {
            loop {
                let event=tokio::select!{_=tx.closed()=>return,event=previous.recv()=>match event {Ok(e)=>e,Err(_)=>return}};
                if tx.send(event).await.is_err(){return;}
            }
        });
    }

    pub fn shell_foreground(&self) -> bool {
        #[cfg(unix)]
        {
            self.child_pid.is_some_and(|pid| {
                self.master
                    .lock()
                    .as_ref()
                    .and_then(|pty| pty.process_group_leader())
                    == Some(pid as i32)
            })
        }
        #[cfg(not(unix))]
        {
            false
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.child_pid
    }

    /// Probe the current working directory and Git branch/changes of this local shell.
    pub async fn probe_cwd_and_git(&self) -> LocalCwdGitInfo {
        let cwd = match self.child_pid {
            Some(pid) => probe_local_cwd(pid).await,
            None => None,
        };
        match cwd {
            Some(dir) => probe_git_status(&dir).await,
            None => LocalCwdGitInfo::default(),
        }
    }
}

#[async_trait]
impl TerminalTransport for LocalPtyTransport {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.events_rx.clone()
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Relaxed) {
            return Err(TransportError::Io("PTY session closed".into()));
        }
        if let Some(source) = &self.directory { source.invalidate(&data); }
        if !self.write_tx.send_normal(PtyWriteCmd::Data(data)) {
            return Err(TransportError::Io("PTY writer closed".into()));
        }
        Ok(())
    }

    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        let guard = self.master.lock();
        if let Some(master) = guard.as_ref() {
            master
                .resize(PtySize {
                    rows: rows.max(1),
                    cols: cols.max(1),
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| TransportError::Io(format!("PTY resize failed: {e}")))?;
        }
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Relaxed) {
            return Err(TransportError::Io("PTY session closed".into()));
        }
        if let Some(source) = &self.directory { source.invalidate(b"\x03"); }
        if !self.write_tx.send_urgent(PtyWriteCmd::Interrupt) {
            return Err(TransportError::Io("PTY writer closed".into()));
        }
        Ok(())
    }

    async fn exec_one_shot(&self, command: &str) -> Result<ExecOutput, TransportError> {
        self.exec_one_shot_with_options(command, crate::types::ExecOneShotOptions::default())
            .await
    }

    async fn exec_one_shot_with_options(
        &self,
        command: &str,
        options: crate::types::ExecOneShotOptions,
    ) -> Result<ExecOutput, TransportError> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        if options
            .cancel
            .as_ref()
            .is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            return Err(TransportError::Cancelled);
        }

        #[cfg(not(windows))]
        let mut cmd = {
            let mut cmd = Command::new("/bin/sh");
            cmd.arg("-lc");
            cmd
        };
        #[cfg(windows)]
        let mut cmd = {
            let root = std::env::var_os("SystemRoot")
                .ok_or_else(|| TransportError::Io("SystemRoot unavailable".into()))?;
            let mut cmd = Command::new(std::path::PathBuf::from(root)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
            cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .kill_on_drop(true);
            cmd
        };
        cmd.arg(command)
            .stdin(if options.stdin.is_some() {
                std::process::Stdio::piped()
            } else {
                std::process::Stdio::null()
            })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| TransportError::Io(format!("local exec failed: {e}")))?;

        if let Some(payload) = options.stdin {
            if let Some(mut child_stdin) = child.stdin.take() {
                let _ = child_stdin.write_all(&payload).await;
                let _ = child_stdin.shutdown().await;
            }
        }

        let max_bytes = options.max_output_bytes.unwrap_or(1024 * 1024).max(1);
        let run_timeout = options
            .run_timeout_ms
            .map(|ms| std::time::Duration::from_millis(ms.max(1)));

        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();

        let read_all = async move {
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let mut out_buf = [0u8; 8192];
            let mut err_buf = [0u8; 8192];
            let mut out_done = stdout_pipe.is_none();
            let mut err_done = stderr_pipe.is_none();

            while !out_done || !err_done {
                tokio::select! {
                    res = async {
                        match stdout_pipe.as_mut() {
                            Some(p) => p.read(&mut out_buf).await,
                            None => std::future::pending().await,
                        }
                    }, if !out_done => {
                        match res {
                            Ok(0) => out_done = true,
                            Ok(n) => {
                                if stdout.len() + stderr.len() + n > max_bytes {
                                    return Err(TransportError::Io(format!(
                                        "SSH command output exceeded {max_bytes} bytes [SSH_EXEC_OUTPUT_LIMIT]"
                                    )));
                                }
                                stdout.extend_from_slice(&out_buf[..n]);
                            }
                            Err(e) => return Err(TransportError::Io(format!("local stdout read failed: {e}"))),
                        }
                    }
                    res = async {
                        match stderr_pipe.as_mut() {
                            Some(p) => p.read(&mut err_buf).await,
                            None => std::future::pending().await,
                        }
                    }, if !err_done => {
                        match res {
                            Ok(0) => err_done = true,
                            Ok(n) => {
                                if stdout.len() + stderr.len() + n > max_bytes {
                                    return Err(TransportError::Io(format!(
                                        "SSH command output exceeded {max_bytes} bytes [SSH_EXEC_OUTPUT_LIMIT]"
                                    )));
                                }
                                stderr.extend_from_slice(&err_buf[..n]);
                            }
                            Err(e) => return Err(TransportError::Io(format!("local stderr read failed: {e}"))),
                        }
                    }
                }
            }
            let status = child
                .wait()
                .await
                .map_err(|e| TransportError::Io(format!("local exec wait failed: {e}")))?;
            Ok(ExecOutput {
                stdout: String::from_utf8_lossy(&stdout).into_owned(),
                stderr: String::from_utf8_lossy(&stderr).into_owned(),
                exit_code: status.code().unwrap_or(-1),
            })
        };

        let cancel_fut = async {
            match &options.cancel {
                Some(tok) => tok.cancelled().await,
                None => std::future::pending().await,
            }
        };

        let timeout_fut = async {
            match run_timeout {
                Some(dur) => tokio::time::sleep(dur).await,
                None => std::future::pending().await,
            }
        };

        tokio::select! {
            biased;
            _ = cancel_fut => Err(TransportError::Cancelled),
            _ = timeout_fut => Err(TransportError::Timeout(format!(
                "Local command execution timed out after {} ms [SSH_EXEC_RUN_TIMEOUT]",
                run_timeout.map(|d| d.as_millis()).unwrap_or(0)
            ))),
            res = read_all => res,
        }
    }

    async fn close(&self) -> Result<(), TransportError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if let Some(source) = &self.directory { source.stop(); }
        self.write_tx.close();
        self.terminate_child();
        let _ = self.master.lock().take();
        let _ = self
            .events_tx
            .try_send(TransportEvent::Status(SessionStatus::Disconnected));
        Ok(())
    }
}

impl LocalPtyTransport {
    pub(super) fn terminate_child(&self) {
        #[cfg(unix)]
        if let Some(pid) = self.child_pid {
            if pid > 0 {
                // Kill the entire PTY process group (e.g., et + ssh + askpass grandchildren).
                unsafe {
                    let _ = libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
                }
            }
        }
        if let Some(mut child) = self.child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LocalPtyTransport {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        self.write_tx.close();
        self.terminate_child();
    }
}

// ---------------------------------------------------------------------------
// Shell Discovery & CWD / Git Probing
// ---------------------------------------------------------------------------

/// Resolve shell executable and default arguments respecting custom settings & WSL `~`.
pub fn resolve_shell_program(config: &LocalPtyConfig) -> (String, Vec<String>) {
    if let Some(program) = &config.program {
        let trimmed = program.trim();
        if !trimmed.is_empty() {
            let args = wsl_launch_args(trimmed, &config.args, config.cwd.is_some(), cfg!(windows));
            return (trimmed.to_string(), args);
        }
    }

    #[cfg(windows)]
    let system_shell = {
        let search=std::env::var_os("PATH").unwrap_or_default();
        ["pwsh.exe","powershell.exe"].into_iter().find_map(|shell|std::env::split_paths(&search)
            .map(|dir|dir.join(shell)).find(|path|path.is_file()).map(|path|path.to_string_lossy().into_owned()))
            .unwrap_or_else(||"powershell.exe".into())
    };
    #[cfg(not(windows))]
    let system_shell = std::env::var("SHELL").ok().filter(|s|!s.trim().is_empty()).unwrap_or_else(||"/bin/bash".into());
    (system_shell,config.args.clone())
}

/// WSL options precede the Linux command. Arguments after that boundary belong to the guest.
pub(super) fn wsl_launch_args(program: &str, input: &[String], explicit_cwd: bool, windows: bool) -> Vec<String> {
    let mut args = input.to_vec();
    let exe = program.trim().rsplit(['/', '\u{5c}']).next().unwrap_or_default();
    if !windows || explicit_cwd || !(exe.eq_ignore_ascii_case("wsl") || exe.eq_ignore_ascii_case("wsl.exe")) {
        return args;
    }
    let mut i = usize::from(args.first().is_some_and(|arg| {
        let id = arg.trim_start_matches('{').trim_end_matches('}');
        id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()
    }));
    if args.get(i).is_some_and(|arg| arg == "~") { return args; }
    while let Some(arg) = args.get(i) {
        if !arg.starts_with('-') || matches!(arg.as_str(), "--" | "--exec" | "-e") { break; }
        if arg == "--cd" || arg.starts_with("--cd=") { return args; }
        if matches!(arg.as_str(), "--distribution" | "-d" | "--distribution-id" | "--user" | "-u" | "--shell-type") {
            i += 1;
        }
        i += 1;
    }
    let at = i.min(args.len());
    args.splice(at..at, ["--cd".into(), "~".into()]);
    args
}

#[cfg(windows)]
mod windows_shells;

static LOCAL_SHELLS_CACHE: std::sync::OnceLock<Vec<LocalShellInfo>> = std::sync::OnceLock::new();

/// Return cached local shells immediately without blocking, or `None` if discovery
/// has not completed yet (safe to call on UI render threads).
pub fn cached_local_shells() -> Option<Vec<LocalShellInfo>> {
    LOCAL_SHELLS_CACHE.get().cloned()
}

/// Discover installed interactive shells on the local machine (cached once per process).
pub fn discover_local_shells() -> Vec<LocalShellInfo> {
    LOCAL_SHELLS_CACHE
        .get_or_init(|| {
            #[cfg(not(windows))]
            {
                let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
                discover_unix_shells(&listed, std::env::var("SHELL").ok().as_deref())
            }
            #[cfg(windows)]
            {
                windows_shells::discover()
            }
        })
        .clone()
}

#[cfg(not(windows))]
pub(super) fn discover_unix_shells(listed:&str,default:Option<&str>)->Vec<LocalShellInfo>{
    let mut seen=HashSet::new();
    let mut paths=Vec::new();
    for raw in listed.lines().map(str::trim).filter(|s|!s.is_empty() && !s.starts_with('#')){
        if let Ok(real)=std::fs::canonicalize(raw) {
            if seen.insert(real) { paths.push(PathBuf::from(raw)); }
        }
    }
    let mut counts=std::collections::HashMap::new();
    for path in &paths{if let Some(name)=path.file_name(){*counts.entry(name.to_owned()).or_insert(0usize)+=1;}}
    let make=|path:&Path,duplicate:bool| {
        let path_string=path.to_string_lossy().into_owned();
        let base=path.file_name()?.to_str()?;
        let mut name=friendly_shell_name(base);
        let id=if duplicate {name=format!("{name} ({path_string})");path_string.trim_start_matches('/').replace(['/', '\u{5c}'],"-")} else {base.into()};
        Some(LocalShellInfo{id,name,path:path_string,args:default_shell_args(base),is_default:false})
    };
    let mut shells:Vec<_>=paths.iter().filter_map(|p|make(p,p.file_name().and_then(|n|counts.get(n)).is_some_and(|n|*n>1))).collect();
    if let Some(name)=default{
        let path=Path::new(name);
        if std::fs::canonicalize(path).is_ok_and(|p|!seen.contains(&p)){
            let duplicate=path.file_name().is_some_and(|n|counts.contains_key(n));
            if let Some(s)=make(path,duplicate){shells.insert(0,s);}
        }
    }
    let chosen=default.and_then(|value|shells.iter().position(|s|s.path==value).or_else(||{
        let basename=Path::new(value).file_name()?.to_str()?;
        shells.iter().position(|s|s.id==basename)
    })).unwrap_or(0);
    if let Some(s)=shells.get_mut(chosen){s.is_default=true;}
    shells
}

#[cfg(any(test, not(windows)))]
pub(super) fn friendly_shell_name(base: &str) -> String {
    match base {
        "zsh" => "Zsh".into(),
        "bash" => "Bash".into(),
        "fish" => "Fish".into(),
        "nu" => "Nushell".into(),
        "pwsh" => "PowerShell".into(),
        "sh" => "sh".into(),
        "dash" => "Dash".into(),
        "tcsh" => "Tcsh".into(),
        "csh" => "Csh".into(),
        "ksh" => "Ksh".into(),
        other => other.to_string(),
    }
}

#[cfg(any(test, not(windows)))]
pub(super) fn default_shell_args(base: &str) -> Vec<String> {
    match base {
        "zsh" | "bash" | "fish" | "sh" | "ksh" => vec!["-l".into()],
        _ => Vec::new(),
    }
}

#[cfg(any(target_os = "linux", test))]
pub fn parse_linux_proc_stat_tpgid(stat: &str) -> Option<u32> {
    let after_comm = stat.rsplit_once(')')?.1;
    // Fields after `)`: 0=state, 1=ppid, 2=pgrp, 3=session, 4=tty_nr, 5=tpgid
    let tpgid: i64 = after_comm.split_whitespace().nth(5)?.parse().ok()?;
    u32::try_from(tpgid).ok().filter(|&id| id > 0)
}

/// Read the working directory of the actual local shell process.
pub async fn probe_local_cwd(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(stat) = tokio::fs::read_to_string(format!("/proc/{pid}/stat")).await {
            if let Some(tpgid) = parse_linux_proc_stat_tpgid(&stat) {
                if tpgid != pid {
                    if let Ok(link) = tokio::fs::read_link(format!("/proc/{tpgid}/cwd")).await {
                        if let Some(path) = link.to_str().filter(|path| path.starts_with('/')) {
                            return Some(path.to_owned());
                        }
                    }
                }
            }
        }
        if let Ok(link) = tokio::fs::read_link(format!("/proc/{pid}/cwd")).await {
            if let Some(path) = link.to_str().filter(|path| path.starts_with('/')) {
                return Some(path.to_owned());
            }
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let binaries: &[&str] = if cfg!(target_os = "macos") { &["/usr/sbin/lsof", "lsof"] } else { &["lsof"] };
        for binary in binaries {
            if let Some(cwd) = lsof_cwd(binary, pid).await {
                return Some(cwd);
            }
        }
    }
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) async fn lsof_cwd(binary: &str, pid: u32) -> Option<String> {
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    let mut child = Command::new(binary)
        .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    const LIMIT: usize = 64 * 1024;
    let mut stdout = child.stdout.take()?.take((LIMIT + 1) as u64);
    tokio::time::timeout(std::time::Duration::from_secs(2), async move {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).await.ok()?;
        if bytes.len() > LIMIT { return None; }
        child.wait().await.ok()?;
        parse_lsof_cwd(std::str::from_utf8(&bytes).ok()?)
    }).await.ok()?
}

#[cfg(any(test, not(windows)))]
pub(super) fn parse_lsof_cwd(output: &str) -> Option<String> {
    let mut is_directory = true;
    let mut path = None;
    for line in output.split('\n') {
        match line.as_bytes().first() {
            Some(b'f') => is_directory = true,
            Some(b't') => is_directory = matches!(line, "tDIR" | "tVDIR"),
            Some(b'n') if is_directory => path = Some(&line[1..]),
            _ => {}
        }
    }
    sanitize_probed_cwd(path?)
}

pub fn sanitize_probed_cwd(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.contains('\0') || path.ends_with(" (deleted)") {return None;}
    if let Some((_, annotation)) = path.strip_suffix(')').and_then(|p| p.rsplit_once(" (")) {
        if let Some((name, _)) = annotation.split_once(": ") {
            if name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && name.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return None;
            }
        }
    }
    Some(path.to_owned())
}

pub use crate::compose_git::{probe_git_branches, probe_git_changes, probe_git_snapshot, probe_git_status};

// ---------------------------------------------------------------------------
// Mosh & Eternal Terminal (ET) PTY Wrappers
// ---------------------------------------------------------------------------

/// Build the command and arguments for spawning `mosh` over a local PTY.
pub fn build_mosh_command(config: &MoshConfig) -> (String, Vec<String>) {
    let bin = config
        .mosh_binary
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "mosh".to_string());

    let mut args = Vec::new();
    let mut ssh_cmd = format!("ssh -p {}", config.port);
    if let Some(ref key_path) = config.ssh_identity_file {
        ssh_cmd.push_str(&format!(" -i {}", shell_escape_arg(key_path)));
    }
    let verify_host_keys = config
        .ssh
        .as_ref()
        .map(|s| s.host_key_policy != crate::types::HostKeyPolicy::AcceptAll)
        .unwrap_or(true);
    let hk_opts = crate::ssh::external_host_key_policy::build_external_host_key_ssh_options(
        None,
        None,
        verify_host_keys,
        crate::ssh::external_host_key_policy::ExternalSshProtocol::Mosh,
        crate::ssh::external_host_key_policy::ExternalSshOptionStyle::Args,
    );
    for opt in hk_opts {
        ssh_cmd.push(' ');
        ssh_cmd.push_str(&opt);
    }
    args.push("--ssh".into());
    args.push(ssh_cmd);

    if let Some(ref server_path) = config.mosh_server_path {
        if !server_path.trim().is_empty() {
            args.push(format!("--server={}", server_path.trim()));
        }
    }
    args.extend(config.extra_args.iter().cloned());
    args.push(format!("{}@{}", config.username, config.hostname));
    (bin, args)
}

const DEFAULT_UTF8_LOCALE: &str = "en_US.UTF-8";

fn is_utf8_locale(value: Option<&str>) -> bool {
    let Some(v) = value else {
        return false;
    };
    let lower = v.to_ascii_lowercase();
    lower.contains("utf-8") || lower.contains("utf8")
}

fn is_empty_or_posix_locale(value: Option<&str>) -> bool {
    match value.map(str::trim) {
        None | Some("") | Some("C") | Some("POSIX") => true,
        _ => false,
    }
}

pub(crate) fn resolve_locale_defaults(
    base_lookup: impl Fn(&str) -> Option<String>,
    overrides: &[(String, String)],
) -> Option<[(&'static str, &'static str); 3]> {
    let effective = |key: &str| -> Option<String> {
        overrides
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .or_else(|| base_lookup(key))
    };
    let lc_all = effective("LC_ALL");
    let lc_ctype = effective("LC_CTYPE");
    let lang = effective("LANG");

    if is_utf8_locale(lc_all.as_deref())
        || is_utf8_locale(lc_ctype.as_deref())
        || is_utf8_locale(lang.as_deref())
    {
        return None;
    }
    if !is_empty_or_posix_locale(lc_all.as_deref())
        || !is_empty_or_posix_locale(lc_ctype.as_deref())
        || !is_empty_or_posix_locale(lang.as_deref())
    {
        return None;
    }
    Some([
        ("LANG", DEFAULT_UTF8_LOCALE),
        ("LC_CTYPE", DEFAULT_UTF8_LOCALE),
        ("LC_ALL", DEFAULT_UTF8_LOCALE),
    ])
}

fn apply_locale_defaults_to_cmd(cmd: &mut CommandBuilder, overrides: &[(String, String)]) {
    if let Some(defaults) = resolve_locale_defaults(|k| std::env::var(k).ok(), overrides) {
        for (k, v) in defaults {
            cmd.env(k, v);
        }
    }
}
