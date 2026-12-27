//! One file and one ordered output queue per recording.
use super::{document_date, file_stamp, safe_segment, LogEchoFilter, Renderer};
use async_channel::{Receiver, Sender, TryRecvError};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant};

const FLUSH_INTERVAL: Duration = Duration::from_millis(500);
const FLUSH_UTF16_UNITS: usize = 64 * 1024;
#[path = "clear.rs"]
mod clear;
pub use clear::{clear_inactive_logs, ClearLogCounts};

type ActiveFiles = HashMap<Arc<same_file::Handle>, PathBuf>;
static ACTIVE_FILES: LazyLock<Mutex<ActiveFiles>> = LazyLock::new(Default::default);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Raw,
    Text,
    Html,
}

pub enum LogTarget {
    Selected {
        path: PathBuf,
        overwrite_confirmed: bool,
    },
    Automatic {
        directory: PathBuf,
    },
}

pub struct LogOptions {
    pub format: LogFormat,
    pub host_label: String,
    pub start_ms: i64,
    pub timestamps: bool,
    pub initial_line: String,
    pub alternate_screen: bool,
}

struct FileTarget {
    file: File,
    identity: Arc<same_file::Handle>,
    path: PathBuf,
}
impl FileTarget {
    fn acquire(path: &Path, overwrite: bool, active: &mut ActiveFiles) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        if fs::metadata(&path).is_ok_and(|metadata| !metadata.is_file()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Session log target is not a regular file",
            ));
        }
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Session log file has no parent"))?
            .canonicalize()?;
        let mut flags = OpenOptions::new();
        flags.write(true);
        if overwrite {
            flags.create(true);
        } else {
            flags.create_new(true);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            flags.mode(0o600);
        }
        let file = flags.open(&path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other(
                "Choose a regular file for the session log",
            ));
        }
        let identity = Arc::new(same_file::Handle::from_file(file.try_clone()?)?);
        if active.contains_key(&identity) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "File is being recorded",
            ));
        }
        if overwrite {
            file.set_len(0)?;
        }
        active.insert(Arc::clone(&identity), parent);
        Ok(Self {
            file,
            identity,
            path,
        })
    }

    fn verify_path(&self) -> io::Result<()> {
        if *self.identity == same_file::Handle::from_path(&self.path)? {
            Ok(())
        } else {
            Err(io::Error::other("The session log file was replaced"))
        }
    }

    fn open(target: LogTarget, options: &LogOptions) -> io::Result<Self> {
        let mut active = ACTIVE_FILES.lock().expect("session log target lock");
        let directory = match target {
            LogTarget::Selected {
                path,
                overwrite_confirmed,
            } => return Self::acquire(&path, overwrite_confirmed, &mut active),
            LogTarget::Automatic { directory } => directory,
        };
        if directory.as_os_str().is_empty() {
            return Err(io::Error::other("No session log directory configured"));
        }
        fs::create_dir_all(&directory)?;
        let root = directory.canonicalize()?;
        let host = root.join(safe_segment(&options.host_label, "unknown"));
        match fs::create_dir(&host) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        if !fs::symlink_metadata(&host)?.is_dir()
            || host.canonicalize()?.parent() != Some(root.as_path())
        {
            return Err(io::Error::other(
                "Session log host directory is outside the configured directory",
            ));
        }
        let ext = options.format.extension();
        let stamp = file_stamp(options.start_ms);
        for suffix in 1_u64.. {
            let name = if suffix == 1 {
                format!("{stamp}.{ext}")
            } else {
                format!("{stamp}-{suffix}.{ext}")
            };
            match Self::acquire(&host.join(name), false, &mut active) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                result => return result,
            }
        }
        Err(io::Error::other("No available session log name"))
    }
}
impl Drop for FileTarget {
    fn drop(&mut self) {
        ACTIVE_FILES
            .lock()
            .expect("session log target lock")
            .remove(&self.identity);
    }
}

enum Event {
    Output(String, i64),
    Command { sent: String, display: String },
    Sudo(String),
    Prepare(mpsc::SyncSender<io::Result<()>>),
}

#[derive(Clone)]
pub struct LogInput {
    queue: Sender<Event>,
    worker: Thread,
}
fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "Session log stopped")
}
impl LogInput {
    async fn enqueue(&self, event: Event) -> io::Result<()> {
        self.queue.send(event).await.map_err(|_| stopped())?;
        self.worker.unpark();
        Ok(())
    }
    pub async fn append(&self, decoded: String, arrival_ms: i64) -> io::Result<()> {
        if decoded.is_empty() {
            return Ok(());
        }
        self.enqueue(Event::Output(decoded, arrival_ms)).await
    }
    pub async fn register_command(&self, sent: String, display: String) -> io::Result<()> {
        self.enqueue(Event::Command { sent, display }).await
    }
    pub async fn register_sudo_input(&self, input: String) -> io::Result<()> {
        if input
            .as_bytes()
            .windows(b"__NETCATTY_SUDO_".len())
            .any(|part| part.eq_ignore_ascii_case(b"__NETCATTY_SUDO_"))
        {
            self.enqueue(Event::Sudo(input)).await?;
        }
        Ok(())
    }
}

pub struct LogWriter {
    input: LogInput,
    path: PathBuf,
    worker: Option<JoinHandle<io::Result<()>>>,
}
impl LogWriter {
    /// Opens the confirmed target synchronously; call from a background task.
    pub fn open(target: LogTarget, options: LogOptions) -> io::Result<Self> {
        let file = FileTarget::open(target, &options)?;
        let path = file.path.clone();
        let (queue, rx) = async_channel::bounded(128);
        let worker = thread::Builder::new()
            .name("session-log".into())
            .spawn(move || Worker::new(file, options).run(rx))?;
        let input = LogInput {
            queue,
            worker: worker.thread().clone(),
        };
        Ok(Self {
            input,
            path,
            worker: Some(worker),
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn input(&self) -> LogInput {
        self.input.clone()
    }
    /// Waits until prior output is visible on disk. May block on file I/O.
    pub fn prepare(&self) -> io::Result<()> {
        let (ack, reply) = mpsc::sync_channel(1);
        self.input
            .queue
            .send_blocking(Event::Prepare(ack))
            .map_err(|_| stopped())?;
        self.input.worker.unpark();
        reply.recv().map_err(|_| stopped())?
    }
    /// Reject further inputs, drain accepted messages and wait for the final file write.
    pub fn stop(mut self) -> io::Result<()> {
        self.close_queue();
        self.worker
            .take()
            .expect("writer owns worker")
            .join()
            .map_err(|_| io::Error::other("Session log worker panicked"))?
    }
    fn close_queue(&self) {
        self.input.queue.close();
        self.input.worker.unpark();
    }
}
impl Drop for LogWriter {
    fn drop(&mut self) {
        self.close_queue();
    }
}

#[derive(PartialEq)]
enum InitialLine {
    None,
    CheckNextChunk,
    HeldCr,
}
struct Worker {
    target: FileTarget,
    format: LogFormat,
    host: String,
    date: String,
    timestamps: bool,
    initial: InitialLine,
    echo: LogEchoFilter,
    renderer: Renderer,
    raw: String,
    committed: u64,
    buffered_units: usize,
    dirty: bool,
    deadline: Option<Instant>,
    retry: Duration,
    arrival: i64,
    render_error: Option<String>,
}
impl Worker {
    fn new(target: FileTarget, options: LogOptions) -> Self {
        let mut worker = Self {
            target,
            format: options.format,
            host: options.host_label,
            date: document_date(options.start_ms),
            timestamps: options.timestamps,
            initial: InitialLine::None,
            echo: LogEchoFilter::default(),
            renderer: Renderer::new(options.alternate_screen),
            raw: String::new(),
            committed: 0,
            buffered_units: 0,
            dirty: options.format != LogFormat::Raw,
            deadline: None,
            retry: Duration::from_millis(250),
            arrival: options.start_ms,
            render_error: None,
        };
        if !options.initial_line.is_empty() {
            worker.buffer(&options.initial_line);
            if !options.initial_line.ends_with(['\r', '\n']) {
                worker.initial = InitialLine::CheckNextChunk;
            }
        }
        worker
    }
    fn run(mut self, rx: Receiver<Event>) -> io::Result<()> {
        loop {
            if self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
            {
                self.flush_periodic();
            }
            match rx.try_recv() {
                Ok(Event::Command { sent, display }) => self.echo.register_command(sent, display),
                Ok(Event::Sudo(input)) => self.echo.register_sudo_input(&input),
                Ok(Event::Output(text, time)) => self.output(text, time),
                Ok(Event::Prepare(reply)) => {
                    let result = self.flush().and_then(|()| self.target.verify_path());
                    if result.is_err() {
                        self.retry_later();
                    }
                    let _ = reply.send(result);
                }
                Err(TryRecvError::Closed) => break,
                Err(TryRecvError::Empty) => match self.deadline {
                    Some(deadline) => {
                        thread::park_timeout(deadline.saturating_duration_since(Instant::now()))
                    }
                    None => thread::park(),
                },
            }
        }
        if self.initial == InitialLine::HeldCr {
            self.buffer("\n\r");
        }
        let tail = std::mem::take(&mut self.echo).finish();
        self.buffer(&tail);
        self.renderer.commit_pending();
        self.dirty |= self.format != LogFormat::Raw;
        self.flush()?;
        self.target.verify_path()
    }
    fn output(&mut self, mut text: String, time: i64) {
        self.arrival = time;
        match std::mem::replace(&mut self.initial, InitialLine::None) {
            InitialLine::CheckNextChunk if text == "\r" => {
                self.initial = InitialLine::HeldCr;
                return;
            }
            InitialLine::CheckNextChunk if text.starts_with('\r') && !text.starts_with("\r\n") => {
                text.insert(0, '\n')
            }
            InitialLine::HeldCr if text.starts_with('\n') => text.insert(0, '\r'),
            InitialLine::HeldCr => text.insert_str(0, "\n\r"),
            _ => {}
        }
        let data = self.echo.append(&text);
        self.buffer(&data);
        if self.buffered_units >= FLUSH_UTF16_UNITS {
            self.flush_periodic();
        }
    }
    fn buffer(&mut self, data: &str) {
        if data.is_empty() || self.render_error.is_some() {
            return;
        }
        if self.format == LogFormat::Raw {
            self.raw.push_str(data);
        } else if let Err(error) = self
            .renderer
            .feed(data, self.timestamps.then_some(self.arrival))
        {
            self.render_error = Some(error);
        }
        self.buffered_units = self
            .buffered_units
            .saturating_add(data.encode_utf16().count());
        self.dirty = true;
        self.deadline
            .get_or_insert_with(|| Instant::now() + FLUSH_INTERVAL);
    }
    fn flush_periodic(&mut self) {
        if self.flush().is_err() {
            self.retry_later();
        }
    }
    fn retry_later(&mut self) {
        self.deadline = self
            .render_error
            .is_none()
            .then(|| Instant::now() + self.retry);
        self.retry = (2 * self.retry).min(Duration::from_secs(5));
        self.buffered_units = 0;
    }
    fn flush(&mut self) -> io::Result<()> {
        if let Some(error) = &self.render_error {
            return Err(io::Error::other(error.clone()));
        }
        if !self.dirty {
            return Ok(());
        }
        let file = &mut self.target.file;
        if self.format == LogFormat::Raw {
            file.seek(SeekFrom::Start(self.committed))?;
            file.write_all(self.raw.as_bytes())?;
            file.flush()?;
            self.committed += self.raw.len() as u64;
            self.raw.clear();
        } else {
            let snapshot =
                self.renderer
                    .snapshot(self.format == LogFormat::Html, &self.host, &self.date);
            file.rewind()?;
            file.write_all(snapshot.as_bytes())?;
            file.set_len(snapshot.len() as u64)?;
            file.flush()?;
        }
        self.buffered_units = 0;
        self.dirty = false;
        self.deadline = None;
        self.retry = Duration::from_millis(250);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct TestDirectory(pub(super) PathBuf);
    impl TestDirectory {
        pub(super) fn new() -> Self {
            let name = format!("netcatty-log-{}", uuid::Uuid::new_v4());
            let root = std::env::temp_dir().join(name);
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn options(format: LogFormat) -> LogOptions {
        LogOptions {
            format,
            host_label: "demo/host".into(),
            start_ms: 1_700_000_000_000,
            timestamps: false,
            initial_line: String::new(),
            alternate_screen: false,
        }
    }

    fn send(input: &LogInput, text: &str) {
        input
            .queue
            .send_blocking(Event::Output(text.into(), 1_700_000_000_000))
            .unwrap();
        input.worker.unpark();
    }

    #[test]
    fn same_host_same_second_keeps_both_and_excludes_the_active_manual_target() {
        let root = TestDirectory::new();
        let open = || {
            LogWriter::open(
                LogTarget::Automatic {
                    directory: root.0.clone(),
                },
                options(LogFormat::Raw),
            )
            .unwrap()
        };
        let first = open();
        let second = open();
        let saved = first.path().to_owned();
        let other = second.path().to_owned();
        assert_ne!(saved, other);
        let host = root.0.join("demo_host").canonicalize().unwrap();
        assert_eq!(saved.parent(), Some(host.as_path()));
        send(&first.input(), "FIRST");
        send(&second.input(), "SECOND");
        let selected = |overwrite_confirmed| LogTarget::Selected {
            path: saved.clone(),
            overwrite_confirmed,
        };
        assert!(LogWriter::open(selected(true), options(LogFormat::Raw)).is_err());
        let alias = root.0.join("same-file.log");
        fs::hard_link(&saved, &alias).unwrap();
        assert!(LogWriter::open(
            LogTarget::Selected {
                path: alias,
                overwrite_confirmed: true
            },
            options(LogFormat::Raw)
        )
        .is_err());
        let stale = first.input();
        first.stop().unwrap();
        assert!(stale.queue.is_closed());
        assert!(LogWriter::open(selected(false), options(LogFormat::Raw)).is_err());
        assert_eq!(fs::read(&saved).unwrap(), b"FIRST");
        let replacement = LogWriter::open(selected(true), options(LogFormat::Raw)).unwrap();
        send(&replacement.input(), "NEW");
        replacement.stop().unwrap();
        second.stop().unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"NEW");
        assert_eq!(fs::read(&other).unwrap(), b"SECOND");
    }

    #[test]
    fn clearing_old_logs_keeps_the_live_recording_writable_until_stop() {
        let root = TestDirectory::new();
        let open = || {
            LogWriter::open(
                LogTarget::Automatic {
                    directory: root.0.clone(),
                },
                options(LogFormat::Raw),
            )
            .unwrap()
        };
        let old = open();
        let live = open();
        let past = old.path().to_owned();
        let current = live.path().to_owned();
        send(&old.input(), "OLD");
        old.stop().unwrap();
        send(&live.input(), "BEFORE");
        live.prepare().unwrap();
        clear_inactive_logs(&root.0).unwrap();
        assert!(!past.exists());
        assert_eq!(fs::read(&current).unwrap(), b"BEFORE");
        send(&live.input(), "AFTER");
        live.stop().unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"BEFOREAFTER");
        clear_inactive_logs(&root.0).unwrap();
        assert!(!current.exists());
    }

    #[test]
    fn retry_keeps_uncommitted_raw_data_and_prepare_rejects_replaced_paths() {
        let root = TestDirectory::new();
        let path = root.0.join("retry.log");
        let target = || LogTarget::Selected {
            path: path.clone(),
            overwrite_confirmed: true,
        };
        let config = options(LogFormat::Raw);
        let open = FileTarget::open(target(), &config).unwrap();
        let mut worker = Worker::new(open, config);
        let read_only = File::open(&path).unwrap();
        let writable = std::mem::replace(&mut worker.target.file, read_only);
        worker.output("once".into(), 0);
        worker.flush_periodic();
        assert_eq!(worker.committed, 0);
        assert_eq!(worker.raw, "once");
        assert!(worker.deadline.is_some());
        worker.target.file = writable;
        worker.flush().unwrap();
        worker.flush().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "once");
        drop(worker);

        let writer = LogWriter::open(target(), options(LogFormat::Text)).unwrap();
        fs::rename(&path, root.0.join("original.txt")).unwrap();
        fs::write(&path, "replaced externally").unwrap();
        send(&writer.input(), "original");
        assert!(writer.prepare().is_err());
        assert!(writer.stop().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "replaced externally");
    }

    #[test]
    fn prepare_and_stop_flush_partial_echo_split_controls_and_html_escape() {
        let root = TestDirectory::new();
        let path = root.0.join("chosen.html");
        let mut config = options(LogFormat::Html);
        config.initial_line = "<prompt>$ ".into();
        config.host_label = "<test>".into();
        let writer = LogWriter::open(
            LogTarget::Selected {
                path: path.clone(),
                overwrite_confirmed: false,
            },
            config,
        )
        .unwrap();
        let input = writer.input();
        input
            .queue
            .send_blocking(Event::Command {
                sent: "HIDDEN_VALUE".into(),
                display: "[hidden]".into(),
            })
            .unwrap();
        for chunk in ["\r", "progress\r\x1b", "[31mHIDDEN_", "VALUE", "\x1b[0m<&>"] {
            send(&input, chunk);
        }
        writer.prepare().unwrap();
        let live = fs::read_to_string(&path).unwrap();
        for expected in [
            "&lt;prompt&gt;$",
            "[hidden]",
            "&lt;&amp;&gt;",
            "--ansi-1",
            "&lt;test&gt;",
        ] {
            assert!(live.contains(expected), "{expected}");
        }
        assert!(!live.contains("HIDDEN_VALUE"));
        input
            .queue
            .send_blocking(Event::Command {
                sent: "unfinished".into(),
                display: String::new(),
            })
            .unwrap();
        send(&input, "unfin");
        writer.stop().unwrap();
        assert!(fs::read_to_string(path).unwrap().contains("unfin"));
    }
    /// Receives the same Bash PTY events as the stock Electron manager in the test-lab driver.
    #[test]
    #[ignore = "run scripts/test-lab/session-log-live-pty.cjs"]
    fn record_reference_pty() {
        use std::io::BufRead;
        let root = PathBuf::from(std::env::var_os("NETCATTY_OWNED_LOG_TEST_DIR").unwrap());
        let mut writers = Vec::new();
        for (name, format) in [
            ("native.log", LogFormat::Raw),
            ("native.txt", LogFormat::Text),
            ("native.html", LogFormat::Html),
        ] {
            let mut config = options(format);
            config.host_label = "<probe>".into();
            config.timestamps = true;
            let target = LogTarget::Selected {
                path: root.join(name),
                overwrite_confirmed: false,
            };
            writers.push(LogWriter::open(target, config).unwrap());
        }
        println!("SESSION_LOG_READY");
        for line in std::io::stdin().lock().lines() {
            let event: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
            for writer in &writers {
                let text = event[1].as_str().unwrap().to_owned();
                let message = match event[0].as_str().unwrap() {
                    "output" => Event::Output(text, event[2].as_i64().unwrap()),
                    "mask" => Event::Command {
                        sent: text,
                        display: event[2].as_str().unwrap().into(),
                    },
                    "sudo" => Event::Sudo(text),
                    _ => panic!("Unexpected test event"),
                };
                writer.input.queue.send_blocking(message).unwrap();
                writer.input.worker.unpark();
            }
        }
        for writer in writers {
            writer.stop().unwrap();
        }
    }
}
