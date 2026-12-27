//! Each transport attempt owns its decoder and the automatic and manual recording streams.
//! Caller-visible activity changes only after a file was opened or fully flushed.
use bytes::Bytes;
use netcatty_domain::session_log::live::{LogOptions, LogTarget, LogWriter};
use netcatty_terminal::terminal_encoding::{encode_terminal_input_bytes, TerminalOutputDecoder};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::runtime::Handle;
use tokio::sync::{watch, Mutex as AsyncMutex};

#[derive(Clone, Debug, Default)]
pub(crate) struct RecordingStatus {
    pub manual_active: bool,
    pub automatic_active: bool,
    pub manual_path: Option<PathBuf>,
    pub automatic_path: Option<PathBuf>,
    pub error: Option<String>,
    manual_id: u64,
}

impl RecordingStatus {
    /// A stopped manual file remains the preferred Open/Reveal target until the next attempt.
    pub fn preferred_path(&self) -> Option<&PathBuf> {
        self.manual_path.as_ref().or(self.automatic_path.as_ref())
    }
}

#[derive(Default)]
struct Writers {
    manual: Option<LogWriter>,
    automatic: HashMap<u64, LogWriter>,
    manual_id: u64,
}

impl Writers {
    fn active(&self, attempt: u64, current: bool) -> impl Iterator<Item = &LogWriter> {
        self.manual
            .iter()
            .filter(move |_| current)
            .chain(self.automatic.get(&attempt))
    }
}

struct SessionRecording {
    writers: AsyncMutex<Writers>,
    status: watch::Sender<RecordingStatus>,
    generation: AtomicU64,
    closed: AtomicBool,
}

pub(crate) struct AttemptSessionLog {
    pub(super) visible_command: Mutex<Option<super::visible_command::Capture>>,
    runtime: Handle,
    owner: Arc<SessionRecording>,
    generation: u64,
    decoder: Mutex<TerminalOutputDecoder>,
    history: Mutex<Option<super::transcript::Transcript>>,
    retired: AtomicBool,
    // Drop only the stopped manual target observed before starting this reconnect.
    inactive_at_start: Option<u64>,
}

impl AttemptSessionLog {
    pub(super) fn new(runtime: Handle, generation: u64) -> Arc<Self> {
        Arc::new(Self {
            visible_command: Mutex::default(),
            runtime,
            owner: Arc::new(SessionRecording {
                writers: AsyncMutex::new(Writers::default()),
                status: watch::channel(RecordingStatus::default()).0,
                generation: AtomicU64::new(generation),
                closed: AtomicBool::new(false),
            }),
            generation,
            retired: AtomicBool::new(false),
            decoder: Mutex::new(TerminalOutputDecoder::default()),
            history: Mutex::default(),
            inactive_at_start: None,
        })
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// Manual recording follows the terminal tab through reconnect. Automatic streams
    /// and decoders belong to one transport. Advancing generation invalidates old choosers.
    pub(super) fn successor(&self, generation: u64) -> Arc<Self> {
        let before = self.status();
        self.owner.generation.store(generation, Ordering::Release);
        self.owner
            .status
            .send_modify(|s| s.automatic_active = false);
        Arc::new(Self {
            visible_command: Mutex::default(),
            runtime: self.runtime.clone(),
            owner: self.owner.clone(),
            generation,
            retired: AtomicBool::new(false),
            decoder: Mutex::new(TerminalOutputDecoder::default()),
            history: Mutex::default(),
            inactive_at_start: (!before.manual_active).then_some(before.manual_id),
        })
    }

    pub(super) async fn connected(&self) {
        let writers = self.owner.writers.lock().await;
        if !self.current() {
            return;
        }
        self.owner.status.send_modify(|s| {
            if writers.manual.is_none() && self.inactive_at_start == Some(writers.manual_id) {
                s.manual_path = None;
            }
            s.automatic_path = None;
        });
    }

    fn current(&self) -> bool {
        self.owner.generation.load(Ordering::Acquire) == self.generation
    }

    pub fn status(&self) -> RecordingStatus {
        self.owner.status.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<RecordingStatus> {
        self.owner.status.subscribe()
    }

    pub fn is_retired(&self) -> bool {
        self.retired.load(Ordering::Acquire)
            || !self.current()
            || self.owner.closed.load(Ordering::Acquire)
    }

    pub async fn start(
        self: &Arc<Self>,
        target: LogTarget,
        options: LogOptions,
    ) -> io::Result<PathBuf> {
        self.open_recording(target, options, false).await.map(|(path, _)| path)
    }

    /// Acquire a new recording without adopting the user's existing stream.
    pub async fn start_script(self: &Arc<Self>, target: LogTarget, options: LogOptions) -> io::Result<u64> {
        self.open_recording(target, options, true).await.map(|(_, id)| id)
    }

    async fn open_recording(self: &Arc<Self>, target: LogTarget, options: LogOptions, script: bool) -> io::Result<(PathBuf, u64)> {
        let log = self.clone();
        self.runtime
            .spawn_blocking(move || {
                let mut writers = log.owner.writers.blocking_lock();
                if log.is_retired() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "This terminal connection has ended",
                    ));
                }
                let manual = matches!(&target, LogTarget::Selected { .. });
                let previous = if manual {
                    writers.manual.as_ref()
                } else {
                    writers.automatic.get(&log.generation)
                };
                if let Some(current) = previous {
                    if script {
                        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Session log is already active"));
                    }
                    return Ok((current.path().to_owned(), writers.manual_id));
                }
                if manual && !writers.automatic.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "Session log is already active",
                    ));
                }
                let next = LogWriter::open(target, options).inspect_err(|e| log.report_error(e))?;
                let path = next.path().to_owned();
                if manual {
                    writers.manual_id += 1;
                    writers.manual = Some(next);
                    log.owner.status.send_modify(|s| {
                        s.manual_id = writers.manual_id;
                        s.manual_active = true;
                        s.manual_path = Some(path.clone());
                        s.error = None;
                    });
                } else {
                    if let Some(running) = writers.manual.take() {
                        let _ = log.finish_writer(Some(running), true);
                        log.owner.status.send_modify(|s| s.manual_path = None);
                    }
                    writers.automatic.insert(log.generation, next);
                    if log.current() {
                        log.owner.status.send_modify(|s| {
                            s.automatic_active = true;
                            s.automatic_path = Some(path.clone());
                            s.error = None;
                        });
                    }
                }
                Ok((path, writers.manual_id))
            })
            .await
            .map_err(io::Error::other)?
    }

    /// Flush the preferred file, then verify it still exists before passing it to the OS.
    pub async fn prepare(self: &Arc<Self>) -> io::Result<Option<PathBuf>> {
        let log = self.clone();
        self.runtime
            .spawn_blocking(move || {
                let writers = log.owner.writers.blocking_lock();
                if !log.current() || log.owner.closed.load(Ordering::Acquire) {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "The terminal session changed",
                    ));
                }
                let status = log.status();
                let Some(path) = status.preferred_path() else {
                    return Ok(None);
                };
                let writer = if status.manual_path.is_some() {
                    writers.manual.as_ref()
                } else {
                    writers
                        .automatic
                        .values()
                        .find(|current| current.path() == path)
                };
                if let Some(current) = writer {
                    current.prepare().inspect_err(|e| log.report_error(e))?;
                }
                if !std::fs::metadata(path)?.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Session log is not a file",
                    ));
                }
                Ok(Some(path.clone()))
            })
            .await
            .map_err(io::Error::other)?
    }

    /// The toolbar owns the manual stream. Automatic recording continues independently.
    pub async fn stop(self: &Arc<Self>) -> io::Result<Option<PathBuf>> {
        self.stop_recording(None).await
    }

    pub async fn stop_script(self: &Arc<Self>, id: u64) -> io::Result<Option<PathBuf>> {
        self.stop_recording(Some(id)).await
    }

    async fn stop_recording(self: &Arc<Self>, expected: Option<u64>) -> io::Result<Option<PathBuf>> {
        let log = self.clone();
        self.runtime
            .spawn_blocking(move || {
                let mut writers = log.owner.writers.blocking_lock();
                if !log.current() || expected.is_some_and(|id| id != writers.manual_id) {
                    return Ok(None);
                }
                log.finish_writer(writers.manual.take(), true)
            })
            .await
            .map_err(io::Error::other)?
    }

    fn finish_writer(
        &self,
        current: Option<LogWriter>,
        manual: bool,
    ) -> io::Result<Option<PathBuf>> {
        let Some(current) = current else {
            return Ok(None);
        };
        let path = current.path().to_owned();
        let result = current.stop();
        if self.current() {
            self.owner.status.send_modify(|s| {
                if manual {
                    s.manual_active = false;
                } else {
                    s.automatic_active = false;
                }
                if let Err(error) = &result {
                    s.error = Some(error.to_string());
                }
            });
        }
        result.map(|()| Some(path))
    }

    fn report_error(&self, error: &io::Error) {
        if self.current() {
            self.owner
                .status
                .send_modify(|s| s.error = Some(error.to_string()));
        }
    }

    pub(super) fn set_encoding(&self, encoding: &str) {
        self.decoder.lock().set_encoding(encoding);
    }

    pub(super) fn encoding(&self) -> &'static str {
        self.decoder.lock().encoding()
    }

    pub(super) fn encode_input(&self, input: Bytes) -> Bytes {
        let encoding = self.encoding();
        if encoding == "utf-8" || input.is_ascii() {
            return input;
        }
        Bytes::from(encode_terminal_input_bytes(&input, encoding))
    }

    pub(super) fn start_history(&self) {
        *self.history.lock() = Some(Default::default());
    }

    pub(super) fn capture_history(&self, text: &str) {
        if let Some(log) = self.history.lock().as_mut() {
            log.append(text);
        }
    }

    pub(super) fn set_exit_notice(&self, notice: String) {
        if let Some(log) = self.history.lock().as_mut() {
            log.exit_notice = Some(notice);
        }
    }

    pub(super) fn finish_history(&self) -> String {
        let history = self.history.lock().take();
        history.map(|log| log.finish()).unwrap_or_default()
    }

    /// A single output reader supplies both the viewing grid and the optional file.
    /// Flush the decoder's trailing sequence once at end-of-stream, even without a logger.
    pub(super) async fn decode(&self, bytes: Option<&[u8]>, arrival_ms: i64) -> String {
        let writers = self.owner.writers.lock().await;
        let decoded = {
            let mut decoder = self.decoder.lock();
            match bytes {
                Some(bytes) => decoder.decode_chunk(bytes),
                None => std::mem::take(&mut *decoder).finish(),
            }
        };
        self.capture_history(&decoded);
        self.append_to_writers(&writers, &decoded, arrival_ms).await;
        decoded
    }

    pub(super) async fn append_output(&self, text: &str, arrival_ms: i64) {
        let writers = self.owner.writers.lock().await;
        self.append_to_writers(&writers, text, arrival_ms).await;
    }

    async fn append_to_writers(&self, writers: &Writers, text: &str, arrival_ms: i64) {
        for current in writers.active(self.generation, self.current()) {
            if let Err(e) = current.input().append(text.to_owned(), arrival_ms).await {
                self.report_error(&e);
            }
        }
    }

    /// Only the write worker calls this after selecting a live transport and accepting a write.
    /// Register before the transport can echo it; ordinary keystrokes never enter the log.
    pub(crate) async fn before_write(&self, sent: &[u8], rewrite: Option<(String, String)>) {
        const MARKER: &[u8] = b"__NETCATTY_SUDO_";
        let sudo = sent
            .windows(MARKER.len())
            .any(|part| part.eq_ignore_ascii_case(MARKER));
        if !sudo && rewrite.is_none() {
            return;
        }
        let writers = self.owner.writers.lock().await;
        if let Some(log) = self.history.lock().as_mut() {
            if sudo {
                if let Ok(text) = std::str::from_utf8(sent) {
                    log.echo.register_sudo_input(text);
                }
            }
            if let Some((actual, display)) = rewrite.as_ref() {
                log.echo.register_command(actual.clone(), display.clone());
            }
        }
        for current in writers.active(self.generation, self.current()) {
            let input = current.input();
            if sudo {
                if let Ok(text) = std::str::from_utf8(sent) {
                    if let Err(e) = input.register_sudo_input(text.to_owned()).await {
                        self.report_error(&e);
                    }
                }
            }
            if let Some((actual, display)) = rewrite.as_ref() {
                if let Err(e) = input
                    .register_command(actual.clone(), display.clone())
                    .await
                {
                    self.report_error(&e);
                }
            }
        }
    }

    /// Invalidate immediately on close, but leave queued I/O to the blocking pool.
    pub(super) fn retire(self: &Arc<Self>) {
        self.visible_command.lock().take();
        if !self.retired.swap(true, Ordering::AcqRel) {
            let log = self.clone();
            self.runtime.spawn_blocking(move || {
                let _ = log.finish_blocking();
            });
        }
    }

    pub(super) fn close_session(self: &Arc<Self>) {
        self.visible_command.lock().take();
        if self.current() && !self.owner.closed.swap(true, Ordering::AcqRel) {
            let log = self.clone();
            self.runtime.spawn_blocking(move || {
                let _ = log.finish_blocking();
            });
        }
    }

    /// Application shutdown waits for a retiring writer even if the tab has already been removed.
    pub(super) fn finish_blocking(&self) -> io::Result<()> {
        self.retired.store(true, Ordering::Release);
        futures::executor::block_on(async {
            let mut writers = self.owner.writers.lock().await;
            let tail = std::mem::take(&mut *self.decoder.lock()).finish();
            for current in writers.active(self.generation, self.current()) {
                if let Err(error) = current
                    .input()
                    .append(tail.clone(), super::now_millis())
                    .await
                {
                    self.report_error(&error);
                }
            }
            let manual = if self.current() && self.owner.closed.load(Ordering::Acquire) {
                self.finish_writer(writers.manual.take(), true)
            } else {
                Ok(None)
            };
            let automatic = self.finish_writer(writers.automatic.remove(&self.generation), false);
            manual.and(automatic).map(|_| ())
        })
    }
}

pub(super) struct RetireOnExit(pub Arc<AttemptSessionLog>);

impl Drop for RetireOnExit {
    fn drop(&mut self) {
        self.0.retire();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use netcatty_domain::session_log::live::LogFormat;
    use std::{fs, path::Path};

    fn selected(path: &Path) -> LogTarget {
        LogTarget::Selected {
            path: path.to_owned(),
            overwrite_confirmed: false,
        }
    }

    fn options() -> LogOptions {
        LogOptions {
            host_label: "local".to_owned(),
            format: LogFormat::Raw,
            start_ms: 0,
            timestamps: false,
            initial_line: String::new(),
            alternate_screen: false,
        }
    }

    #[tokio::test]
    async fn script_log_cannot_take_over_or_stop_a_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let log = AttemptSessionLog::new(Handle::current(), 1);
        let first = dir.path().join("script.log");
        let second = dir.path().join("user.log");
        let token = log.start_script(selected(&first), options()).await.unwrap();
        log.stop().await.unwrap();
        log.start(selected(&second), options()).await.unwrap();
        assert!(log.start_script(selected(&first), options()).await.is_err());
        assert_eq!(log.stop_script(token).await.unwrap(), None);
        log.decode(Some(b"still recording"), 1).await;
        log.stop().await.unwrap();
        assert_eq!(fs::read(second).unwrap(), b"still recording");
    }

    #[tokio::test]
    async fn an_old_attempt_cannot_start_stop_or_overwrite_a_reconnected_session() {
        let dir = tempfile::tempdir().unwrap();
        let old = AttemptSessionLog::new(Handle::current(), 1);
        let previous_file = dir.path().join("old.log");
        old.start(selected(&previous_file), options())
            .await
            .unwrap();
        old.decode(Some(b"older\r\n"), 1).await;
        old.retire();

        let new = AttemptSessionLog::new(Handle::current(), 1);
        let current_file = dir.path().join("new.log");
        new.start(selected(&current_file), options()).await.unwrap();
        let unused = dir.path().join("unused.log");
        assert_eq!(
            new.start(selected(&unused), options()).await.unwrap(),
            current_file
        );
        assert!(!unused.exists());

        let target = LogTarget::Selected {
            path: current_file.clone(),
            overwrite_confirmed: true,
        };
        assert!(old.start(target, options()).await.is_err());
        // A late EOF and a repeated displacement both address the old handle.
        old.retire();
        old.stop().await.unwrap();
        new.decode(Some(b"newer\r\n"), 2).await;
        assert_eq!(new.status().manual_path.as_ref(), Some(&current_file));
        assert!(!old.status().manual_active);
        assert_eq!(new.prepare().await.unwrap().unwrap(), current_file);
        new.stop().await.unwrap();
        assert_eq!(fs::read(previous_file).unwrap(), b"older\r\n");
        assert_eq!(fs::read(&current_file).unwrap(), b"newer\r\n");
        assert_eq!(
            new.subscribe().borrow().manual_path.as_ref(),
            Some(&current_file)
        );
    }

    #[tokio::test]
    async fn same_decoded_text_reaches_the_grid_and_file_before_close_flush() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gb.log");
        let log = AttemptSessionLog::new(Handle::current(), 1);
        log.set_encoding("gb18030");
        log.start(selected(&path), options()).await.unwrap();
        let wire = log.encode_input(Bytes::from_static("中文".as_bytes()));
        assert_eq!(wire.as_ref(), &[0xd6, 0xd0, 0xce, 0xc4]);
        let mut screen = String::new();
        for byte in wire {
            screen.push_str(&log.decode(Some(&[byte]), 1).await);
        }
        assert_eq!(screen, "中文");
        log.set_encoding("utf-8");
        assert!(log.decode(Some(&[0xe2]), 2).await.is_empty());
        screen.push_str(&log.decode(None, 3).await);
        assert_eq!(screen, "中文\u{fffd}");
        log.stop().await.unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), screen);
        log.decode(Some(b"outside the interval"), 4).await;
        let next = dir.path().join("second.log");
        log.start(selected(&next), options()).await.unwrap();
        log.before_write(
            b"wrapped invocation",
            Some(("wrapped invocation".into(), "clean".into())),
        )
        .await;
        log.decode(Some(b"wrapped invo"), 5).await;
        log.decode(Some(b"cation\r\n"), 6).await;
        log.stop().await.unwrap();
        assert_eq!(fs::read(next).unwrap(), b"clean\r\n");
    }

    #[tokio::test]
    async fn manual_start_is_refused_while_automatic_recording_runs() {
        let dir = tempfile::tempdir().unwrap();
        let log = AttemptSessionLog::new(Handle::current(), 1);
        let automatic = log
            .start(
                LogTarget::Automatic {
                    directory: dir.path().to_owned(),
                },
                options(),
            )
            .await
            .unwrap();
        let manual = dir.path().join("private.log");
        let refused = log.start(selected(&manual), options()).await.unwrap_err();
        assert_eq!(refused.to_string(), "Session log is already active");
        assert!(!manual.exists());
        assert!(!log.status().manual_active);
        assert!(log.status().automatic_active);
        log.decode(Some(b"before\n"), 0).await;
        assert_eq!(log.prepare().await.unwrap().unwrap(), automatic);
        let closing = log.clone();
        tokio::task::spawn_blocking(move || closing.finish_blocking())
            .await
            .unwrap()
            .unwrap();
        assert!(!log.status().automatic_active);
        assert_eq!(fs::read(automatic).unwrap(), b"before\n");
    }

    #[tokio::test]
    async fn automatic_start_stops_a_running_manual_recording_and_keeps_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let log = AttemptSessionLog::new(Handle::current(), 1);
        let manual = dir.path().join("ongoing.log");
        log.start(selected(&manual), options()).await.unwrap();
        log.decode(Some(b"during manual\n"), 0).await;
        let automatic = log
            .start(
                LogTarget::Automatic {
                    directory: dir.path().join("auto"),
                },
                options(),
            )
            .await
            .unwrap();
        assert!(!log.status().manual_active);
        assert!(log.status().automatic_active);
        assert_eq!(fs::read(&manual).unwrap(), b"during manual\n");
        assert_eq!(log.prepare().await.unwrap().unwrap(), automatic);
        log.decode(Some(b"after\n"), 0).await;
        let closing = log.clone();
        tokio::task::spawn_blocking(move || closing.finish_blocking())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&manual).unwrap(), b"during manual\n");
        assert_eq!(fs::read(&automatic).unwrap(), b"after\n");
    }

    #[tokio::test]
    async fn manual_file_follows_reconnect_without_automatic_recording() {
        let dir = tempfile::tempdir().unwrap();
        let old = AttemptSessionLog::new(Handle::current(), 1);
        let manual = dir.path().join("ongoing.log");
        old.start(selected(&manual), options()).await.unwrap();
        old.decode(Some(b"first\n"), 0).await;
        old.retire(); // A clean PTY exit before the user reconnects.
        let newer = old.successor(2);
        newer.connected().await;
        assert!(newer.status().manual_active);
        // These late callbacks would otherwise finalize the transferred manual recording.
        old.close_session();
        assert_eq!(old.stop().await.unwrap(), None);
        old.decode(Some(b"stale"), 0).await;
        newer.decode(Some(b"second\n"), 0).await;
        assert_eq!(newer.prepare().await.unwrap().unwrap(), manual);
        newer.stop().await.unwrap();
        newer.retire();
        let last = newer.successor(3);
        assert_eq!(last.prepare().await.unwrap().unwrap(), manual);
        last.connected().await;
        assert_eq!(last.prepare().await.unwrap(), None);
        last.close_session();
        let end = old.clone();
        tokio::task::spawn_blocking(move || end.finish_blocking())
            .await
            .unwrap()
            .unwrap();
        let end = newer.clone();
        tokio::task::spawn_blocking(move || end.finish_blocking())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(&manual).unwrap(), b"first\nsecond\n");
    }
}
