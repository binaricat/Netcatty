use super::*;
use netcatty_terminal::TerminalEngine;
use netcatty_transport::ai::tool_executors::TerminalExecOutput;
use tokio::sync::oneshot;
use visible_jobs::Job;

type Outcome = Result<TerminalExecOutput, String>;
const NOT_READY: &str = "Wait for an empty, idle shell prompt before executing a command.";

impl TerminalSessionManager {
    pub(crate) fn has_visible_job(&self, id: &str) -> bool {
        self.sessions.get(id).is_some_and(|target| self.visible_jobs.busy(id, target.boot_epoch))
    }

    pub(crate) fn run_visible_command(
        &self,
        id: &str,
        command: &str,
        cx: &App,
    ) -> Result<async_channel::Receiver<Outcome>, String> {
        self.enqueue_visible_command(id, command, None, cx)
    }

    pub(super) fn enqueue_visible_command(
        &self,
        id: &str,
        command: &str,
        job: Option<Arc<Job>>,
        cx: &App,
    ) -> Result<async_channel::Receiver<Outcome>, String> {
        let target = self.sessions.get(id).ok_or("Terminal session not found.")?;
        if self.visible_jobs.busy(id, target.boot_epoch) {
            return Err("Session already has a long-running command in progress. Wait for it to finish or stop it before starting another command.".into());
        }
        let session = target.entity.read(cx);
        let adapter = &target.adapter;
        match &target.spec {
            TerminalLaunchSpec::Local(config) if cfg!(unix) => {
                let (program, _) = netcatty_transport::local_pty::resolve_shell_program(config);
                if !matches!(
                    program.rsplit('/').next(),
                    Some("sh" | "bash" | "dash" | "zsh" | "ksh" | "ash")
                ) {
                    return Err("Visible command execution requires a POSIX shell.".into());
                }
            }
            TerminalLaunchSpec::Ssh(_) => {}
            _ => return Err("Visible command execution requires a local or SSH shell.".into()),
        }
        if !session.ready_for_context_command() || adapter.upload.lock().is_some() {
            return Err(NOT_READY.into());
        }
        if adapter.recording.encoding() != "utf-8" {
            return Err("Visible command execution requires UTF-8.".into());
        }
        let revision = adapter.compose_source.revision.load(Ordering::Acquire);
        let (result, rx) = async_channel::bounded(1);
        let id = uuid::Uuid::new_v4().simple().to_string();
        let bytes = wrap_command(&id, command, job.is_some())?;
        let write = Write {
            job,
            id,
            bytes,
            revision,
            adapter: Arc::downgrade(adapter),
            engine: session.engine.clone(),
            result,
        };
        adapter.advance_input_version();
        adapter
            .write_tx
            .try_send(AdapterCommand::Visible(Box::new(write)))
            .map_err(|_| "Terminal writer is unavailable.")?;
        Ok(rx)
    }
}

#[cfg(test)]
fn wrap(id: &str, command: &str) -> Result<Bytes, String> {
    wrap_command(id, command, false)
}

fn wrap_command(id: &str, command: &str, long: bool) -> Result<Bytes, String> {
    if command.trim().is_empty()
        || command
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("Invalid terminal command.".into());
    }
    let quoted = command
        .replace('\\', "\\\\")
        .replace('\'', "\\0047")
        .replace('\n', "\\n")
        .replace('\t', "\\t");
    let body = format!(
        "_nc=$(command printf '%b' '{quoted}'); command printf '\\036{id}S\\037%s\\n\\036{id}B\\037' \"$_nc\"; PAGER=cat SYSTEMD_PAGER= GIT_PAGER=cat LESS= eval \"$_nc\""
    );
    let line = if long {
        format!(
            " ( trap 'command printf \"\\n\"; exit 130' INT; trap 'command printf \"\\036{id}E%d\\037\" \"$?\"' EXIT; ( {body} ) )\r"
        )
    } else {
        format!(" ( {body} ); command printf '\\036{id}E%d\\037' \"$?\"\r")
    };
    if line.len() > 4095 {
        return Err("Command exceeds the interactive terminal line limit.".into());
    }
    Ok(Bytes::from(line))
}

pub(super) struct Write {
    job: Option<Arc<Job>>,
    id: String,
    bytes: Bytes,
    revision: u64,
    adapter: std::sync::Weak<LiveTerminalAdapter>,
    engine: Arc<TerminalEngine>,
    result: async_channel::Sender<Outcome>,
}

impl Write {
    pub(super) async fn submit(
        self,
        transport: Arc<dyn TerminalTransport>,
        log: &Arc<AttemptSessionLog>,
        context: &compose_context::SessionContextSource,
    ) {
        let (done, mut completion) = oneshot::channel();
        {
            let Some(adapter) = self.adapter.upgrade() else {
                return;
            };
            let upload = adapter.upload.lock();
            let mut active = log.visible_command.lock();
            if self.result.is_closed() || self.job.as_ref().is_some_and(|job| job.cancelled()) {
                return;
            }
            if upload.is_some()
                || active.is_some()
                || adapter.is_closed()
                || log.is_retired()
                || !context.can_write(self.revision)
                || !self.engine.idle_prompt_visible()
            {
                let _ = self.result.try_send(Err(NOT_READY.into()));
                return;
            }
            let mut capture = Capture::new(&self.id, done);
            capture.job = self.job.clone();
            *active = Some(capture);
        }
        let submitted = tokio::select! {
            biased;
            _ = self.result.closed() => None,
            result = transport.write_classified(self.bytes) => Some(result),
        };
        if !matches!(submitted, Some(Ok(()))) {
            log.visible_command.lock().take();
            if let Some(Err(error)) = submitted {
                let _ = self.result.try_send(Err(error.to_string()));
            }
            return;
        }
        let log = log.clone();
        tokio::spawn(async move {
            let start_timeout = tokio::time::sleep(Duration::from_secs(if self.job.is_some() {
                30
            } else {
                10
            }));
            tokio::pin!(start_timeout);
            let mut started = false;
            let mut interrupted = false;
            loop {
                tokio::select! {
                    biased;
                    outcome = &mut completion => {
                        let Ok(outcome) = outcome else { return };
                        for _ in 0..50 {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                            if self.engine.idle_prompt_visible() || self.result.is_closed() {
                                break;
                            }
                        }
                        let _ = self.result.try_send(outcome);
                        return;
                    }
                    _ = self.result.closed() => break,
                    _ = async {
                        let Some(job) = &self.job else { return };
                        job.interrupt_requested().await;
                    }, if self.job.is_some() && !interrupted => {
                        interrupted = true;
                        let owned = log.visible_command.lock().as_ref().is_some_and(|c| c.id == self.id && !c.user_interrupted);
                        if owned && !log.is_retired() {
                            let _ = transport.interrupt().await;
                        }
                    }
                    _ = &mut start_timeout, if !started => {
                        started = log.visible_command.lock().as_ref().is_some_and(|c| c.id == self.id && c.stage != Stage::Echo);
                        if !started { break; }
                    }
                }
            }
            let cancelled = {
                let mut active = log.visible_command.lock();
                if active.as_ref().is_some_and(|c| c.id == self.id) {
                    active.take()
                } else {
                    None
                }
            };
            if let Some(capture) = cancelled {
                if !interrupted
                    && !capture.user_interrupted
                    && !capture.input_changed
                    && !log.is_retired()
                {
                    let _ = transport.interrupt().await;
                }
                let _ = self
                    .result
                    .try_send(Err("The shell did not start the command.".into()));
            }
        });
    }
}

#[derive(PartialEq)]
enum Stage {
    Echo,
    Command,
    Output,
}

pub(super) struct Capture {
    job: Option<Arc<Job>>,
    id: String,
    stage: Stage,
    carry: Vec<u8>,
    output: Vec<u8>,
    input_changed: bool,
    user_interrupted: bool,
    done: oneshot::Sender<Outcome>,
}

impl Capture {
    fn new(id: &str, done: oneshot::Sender<Outcome>) -> Self {
        Self {
            job: None,
            id: id.into(),
            stage: Stage::Echo,
            carry: Vec::new(),
            output: Vec::new(),
            input_changed: false,
            user_interrupted: false,
            done,
        }
    }

    fn emit(&mut self, bytes: &[u8], visible: &mut Vec<u8>) {
        if self.stage != Stage::Echo {
            visible.extend_from_slice(bytes);
        }
        if self.stage == Stage::Output && !self.input_changed {
            if let Some(job) = &self.job {
                job.append(bytes);
                return;
            }
            let room = MAX_TRANSCRIPT_BYTES + 1 - self.output.len();
            self.output
                .extend_from_slice(&bytes[..room.min(bytes.len())]);
        }
    }

    fn feed(&mut self, bytes: &[u8], visible: &mut Vec<u8>) -> Option<i32> {
        let mut data = std::mem::take(&mut self.carry);
        data.extend_from_slice(bytes);
        let mut rest = data.as_slice();
        while let Some(start) = rest.iter().position(|b| *b == 0x1e) {
            self.emit(&rest[..start], visible);
            rest = &rest[start..];
            let Some(end) = rest.iter().take(40).position(|b| *b == 0x1f) else {
                if rest.len() < 40 {
                    self.carry.extend_from_slice(rest);
                    return None;
                }
                self.emit(&rest[..1], visible);
                rest = &rest[1..];
                continue;
            };
            let tag = rest[1..end].strip_prefix(self.id.as_bytes());
            match (&self.stage, tag) {
                (Stage::Echo, Some(b"S")) => self.stage = Stage::Command,
                (Stage::Command, Some(b"B")) => {
                    self.stage = Stage::Output;
                    if let Some(job) = &self.job {
                        job.started();
                    }
                }
                (Stage::Output, Some([b'E', status @ ..]))
                    if !status.is_empty()
                        && status.len() <= 3
                        && status.iter().all(u8::is_ascii_digit) =>
                {
                    visible.extend_from_slice(&rest[end + 1..]);
                    return Some(
                        status
                            .iter()
                            .fold(0, |code, n| code * 10 + i32::from(n - b'0')),
                    );
                }
                _ => {
                    self.emit(&rest[..1], visible);
                    rest = &rest[1..];
                    continue;
                }
            }
            rest = &rest[end + 1..];
        }
        self.emit(rest, visible);
        None
    }

    fn finish(self, code: i32) {
        let outcome = if self.input_changed {
            Err("Terminal input changed during execution; output withheld.".into())
        } else if self.output.len() > MAX_TRANSCRIPT_BYTES {
            Err("Terminal output exceeded the capture limit.".into())
        } else {
            let text = netcatty_terminal::strip_ansi(&String::from_utf8_lossy(&self.output))
                .replace("\r\n", "\n");
            Ok(TerminalExecOutput {
                stdout: text.trim_end_matches('\n').to_owned(),
                stderr: String::new(),
                exit_code: Some(code),
            })
        };
        let _ = self.done.send(outcome);
    }
}

pub(super) fn note_input(log: &AttemptSessionLog, bytes: &[u8]) {
    let mut active = log.visible_command.lock();
    if let Some(capture) = active.as_mut().filter(|c| c.job.is_some()) {
        let job = capture.job.as_ref().unwrap();
        if bytes == [3] {
            capture.user_interrupted = true;
            job.user_interrupt();
            return;
        }
        job.withhold();
    }
    if bytes == [3] {
        active.take();
    } else if let Some(capture) = active.as_mut() {
        capture.input_changed = true;
    }
}

pub(super) fn filter(log: &AttemptSessionLog, bytes: Bytes) -> Bytes {
    let mut active = log.visible_command.lock();
    let Some(capture) = active.as_mut() else {
        return bytes;
    };
    let mut visible = Vec::new();
    if let Some(code) = capture.feed(&bytes, &mut visible) {
        active.take().unwrap().finish(code);
    }
    Bytes::from(visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "12345678123456781234567812345678";

    #[test]
    fn command_and_output_cross_packet_boundaries_without_exposing_frames() {
        let raw = format!(
            "echoed wrapper\r\n\x1e{ID}S\x1fecho 你好\r\n\x1e{ID}B\x1f\x1b[32m你好\x1b[0m\r\n\x1e{ID}E127\x1f$ "
        );
        for size in 1..=raw.len() {
            let (tx, mut rx) = oneshot::channel();
            let mut capture = Capture::new(ID, tx);
            let mut visible = Vec::new();
            let mut status = None;
            for chunk in raw.as_bytes().chunks(size) {
                if status.is_none() {
                    status = capture.feed(chunk, &mut visible);
                } else {
                    visible.extend_from_slice(chunk);
                }
            }
            assert_eq!(visible, "echo 你好\r\n\x1b[32m你好\x1b[0m\r\n$ ".as_bytes());
            capture.finish(status.unwrap());
            let output = rx.try_recv().unwrap().unwrap();
            assert_eq!(output.stdout, "你好");
            assert_eq!(output.exit_code, Some(127));
        }
    }

    #[test]
    fn live_input_is_not_returned_to_the_model() {
        let (tx, mut rx) = oneshot::channel();
        let mut capture = Capture::new(ID, tx);
        capture.stage = Stage::Output;
        capture.input_changed = true;
        let mut visible = Vec::new();
        capture.emit(b"private typed draft", &mut visible);
        assert_eq!(visible, b"private typed draft");
        assert!(capture.output.is_empty());
        capture.finish(0);
        assert!(rx.try_recv().unwrap().is_err());
    }

    #[test]
    fn untrusted_input_cannot_send_terminal_controls_or_overrun_the_line() {
        for command in ["", "\x03", "a\rb", "\x1b[2J", "\x00", &"x".repeat(4096)] {
            assert!(wrap(ID, command).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn posix_shell_returns_the_real_command_output_and_exit_status() {
        let command = "printf '%s\\n' '123' 'a$b' \"it's\"\nprintf 'last' >&2; exit 7";
        let wrapped = wrap(ID, command).unwrap();
        let mut shell = std::process::Command::new("/bin/sh");
        let result = shell
            .env_clear()
            .current_dir("/")
            .args([
                "-c",
                std::str::from_utf8(&wrapped[..wrapped.len() - 1]).unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(result.stderr, b"last");
        let (tx, mut rx) = oneshot::channel();
        let mut capture = Capture::new(ID, tx);
        let mut visible = Vec::new();
        let code = capture.feed(&result.stdout, &mut visible).unwrap();
        capture.finish(code);
        let output = rx.try_recv().unwrap().unwrap();
        assert_eq!(output.exit_code, Some(7));
        assert_eq!(output.stdout, "123\na$b\nit's");
        assert_eq!(visible, format!("{command}\n123\na$b\nit's\n").as_bytes());
    }
}
