//! Bounded one-shot SSH `exec` (`electron/bridges/boundedSshExec.cjs`).
//!
//! Enforces:
//! - Separate channel-open timeout (`DEFAULT_SSH_EXEC_OPEN_TIMEOUT_MS = 15_000`)
//!   and command-run timeout (`DEFAULT_SSH_EXEC_RUN_TIMEOUT_MS = 10 * 60_000`)
//! - Combined stdout + stderr output cap (`DEFAULT_SSH_EXEC_MAX_OUTPUT_BYTES = 64 * 1024`)
//!   returning `SSH_EXEC_OUTPUT_LIMIT` and terminating the remote stream
//! - Cancellation (`CancellationToken`) during both open and execution, sending
//!   `SIGKILL` (`Sig::KILL`) + closing the channel on timeout/abort/limit
//! - Abandoned-open fencing (`SSH_EXEC_OPEN_PENDING`) when `invalidate_on_open_timeout`
//!   or `invalidate_transport_on_abort` is `false`
//! - Relay-safe completion: waits for BOTH `ExitStatus` AND `Eof` (without truncating
//!   trailing chunks or closing early while a background child holds the pipe), then
//!   hangs up the channel itself so JumpServer-style relays that omit `CHANNEL_CLOSE`
//!   never stall until `run_timeout`; also honors `Close` when no `ExitStatus` arrives.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use russh::client::Msg;
use russh::{Channel, ChannelMsg, Sig};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::ssh::bounded_channel::{open_bounded_ssh_channel, BoundedChannelOpenOptions};
use crate::ssh::transport_invalidation::InvalidatableTransport;
use crate::types::{ExecOutput, TransportError};

pub const DEFAULT_SSH_EXEC_OPEN_TIMEOUT_MS: u64 = 15_000;
pub const AUXILIARY_EXEC_TIMEOUT_MS: u64 = 15_000;
pub const DEFAULT_SSH_EXEC_RUN_TIMEOUT_MS: u64 = 10 * 60_000;
pub const DEFAULT_SSH_EXEC_MAX_OUTPUT_BYTES: usize = 64 * 1024;

pub const CODE_EXEC_OPEN_TIMEOUT: &str = "SSH_EXEC_OPEN_TIMEOUT";
pub const CODE_EXEC_OPEN_PENDING: &str = "SSH_EXEC_OPEN_PENDING";
pub const CODE_EXEC_RUN_TIMEOUT: &str = "SSH_EXEC_RUN_TIMEOUT";
pub const CODE_EXEC_OUTPUT_LIMIT: &str = "SSH_EXEC_OUTPUT_LIMIT";
pub const CODE_EXEC_ABORTED: &str = "ABORT_ERR";

/// Configuration for `execute_bounded_ssh_command`.
#[derive(Clone, Debug)]
pub struct BoundedExecOptions {
    pub opening_timeout: Duration,
    pub run_timeout: Duration,
    pub max_output_bytes: usize,
    pub cancel: Option<CancellationToken>,
    pub invalidate_on_open_timeout: bool,
    pub invalidate_transport_on_abort: bool,
    pub stdin: Option<Vec<u8>>,
    pub discard_stdout: bool,
    /// When true, closing without an `ExitStatus` returns an error (used by archive ops).
    pub require_exit_status: bool,
}

impl Default for BoundedExecOptions {
    fn default() -> Self {
        Self {
            opening_timeout: Duration::from_millis(DEFAULT_SSH_EXEC_OPEN_TIMEOUT_MS),
            run_timeout: Duration::from_millis(DEFAULT_SSH_EXEC_RUN_TIMEOUT_MS),
            max_output_bytes: DEFAULT_SSH_EXEC_MAX_OUTPUT_BYTES,
            cancel: None,
            invalidate_on_open_timeout: true,
            invalidate_transport_on_abort: true,
            stdin: None,
            discard_stdout: false,
            require_exit_status: false,
        }
    }
}

/// Output captured from a bounded exec command, including optional signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub exit_signal: Option<String>,
}

impl From<BoundedExecOutput> for ExecOutput {
    fn from(out: BoundedExecOutput) -> Self {
        ExecOutput {
            stdout: out.stdout,
            stderr: out.stderr,
            exit_code: out.exit_code.unwrap_or(0),
        }
    }
}

/// Typed error returned by bounded SSH exec operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedExecError {
    pub code: &'static str,
    pub message: String,
    pub is_abort: bool,
    /// Cancellation won after start_exec succeeded but before a terminal event.
    pub aborted_in_flight: bool,
    pub is_timeout: bool,
}

impl std::fmt::Display for BoundedExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}]", self.message, self.code)
    }
}

impl std::error::Error for BoundedExecError {}

impl From<BoundedExecError> for TransportError {
    fn from(err: BoundedExecError) -> Self {
        if err.is_abort {
            TransportError::Cancelled
        } else if err.is_timeout {
            TransportError::Timeout(err.to_string())
        } else {
            TransportError::Io(err.to_string())
        }
    }
}

/// Abstract stream interface for `execute_bounded_ssh_command`, implemented for
/// real `russh::Channel<Msg>` and mock streams in unit tests.
pub enum ExecStreamEvent {
    Stdout(Vec<u8>),
    Stderr(Vec<u8>),
    ExitStatus(i32),
    ExitSignal {
        signal_name: String,
        error_message: String,
    },
    StdoutEof,
    StderrEof,
    ChannelEof,
    Close(Option<i32>),
    Failure(String),
    Error(String),
}

#[async_trait::async_trait]
pub trait BoundedExecStream: Send {
    async fn start_exec(&mut self, command: &str, stdin: Option<&[u8]>) -> Result<(), String>;
    async fn next_event(&mut self) -> Option<ExecStreamEvent>;
    async fn terminate(&mut self);
}

#[async_trait::async_trait]
impl BoundedExecStream for Channel<Msg> {
    async fn start_exec(&mut self, command: &str, stdin: Option<&[u8]>) -> Result<(), String> {
        self.exec(true, command.as_bytes().to_vec())
            .await
            .map_err(|e| e.to_string())?;
        if let Some(payload) = stdin {
            if !payload.is_empty() {
                self.data(payload).await.map_err(|e| e.to_string())?;
            }
            let _ = self.eof().await;
        }
        Ok(())
    }

    async fn next_event(&mut self) -> Option<ExecStreamEvent> {
        loop {
            let msg = self.wait().await?;
            match msg {
                ChannelMsg::Data { data } => return Some(ExecStreamEvent::Stdout(data.to_vec())),
                ChannelMsg::ExtendedData { data, ext: 1 } => {
                    return Some(ExecStreamEvent::Stderr(data.to_vec()))
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    return Some(ExecStreamEvent::ExitStatus(exit_status as i32))
                }
                ChannelMsg::ExitSignal {
                    signal_name,
                    error_message,
                    ..
                } => {
                    return Some(ExecStreamEvent::ExitSignal {
                        signal_name: format!("{signal_name:?}"),
                        error_message,
                    })
                }
                ChannelMsg::Eof => return Some(ExecStreamEvent::ChannelEof),
                ChannelMsg::Close => return Some(ExecStreamEvent::Close(None)),
                ChannelMsg::Failure => {
                    return Some(ExecStreamEvent::Failure("Server rejected the command".into()))
                }
                _ => continue,
            }
        }
    }

    async fn terminate(&mut self) {
        // Best-effort SIGKILL before tearing down the channel (#3187).
        let _ = self.signal(Sig::KILL).await;
        let _ = self.eof().await;
        let _ = self.close().await;
    }
}

/// Wraps a POSIX command with a remote watchdog timer that SIGKILLs the probe
/// shell and its entire descendant process tree (PPID walk via `ps` + `awk`)
/// once `timeout_secs` has elapsed, and immediately reaps the watchdog + its
/// pending `sleep` child on normal exit (`sessionOps.cjs:98-125`).
pub fn with_remote_watchdog(command: &str, timeout_secs: u64) -> String {
    let secs = timeout_secs.max(1);
    const DESCENDANT_TREE_AWK: &str = "{ pp[$1+0]=$2+0 } END { for (p in pp) { q=p+0; d=0; while (q>0 && d<4096) { if (q==root) { printf \"%s \", p+0; break } if (q==self) break; q=pp[q]+0; d++ } } }";
    let watchdog = format!(
        "( sleep {secs} && nc_self=$(exec sh -c 'echo $PPID' 2>/dev/null) && nc_tree=$(ps -e -o pid= -o ppid= 2>/dev/null | awk -v root=\"$$\" -v self=\"$nc_self\" '{DESCENDANT_TREE_AWK}') && kill -9 $nc_tree \"$$\" 2>/dev/null ) </dev/null >/dev/null 2>&1 & nc_watchdog_pid=$!"
    );
    format!(
        "{watchdog}; {command}; nc_status=$?; nc_kids=$(ps -e -o pid= -o ppid= 2>/dev/null | awk -v root=\"$nc_watchdog_pid\" -v self=\"-1\" '{DESCENDANT_TREE_AWK}'); kill -9 $nc_kids \"$nc_watchdog_pid\" 2>/dev/null; exit $nc_status"
    )
}

/// Wraps a POSIX probe command in `exec sh -c '<watchdog>'` so non-POSIX login
/// shells (fish/zsh) can safely execute the POSIX watchdog (`sessionOps.cjs:130-135`).
pub fn with_posix_remote_watchdog(command: &str, timeout_ms: u64) -> String {
    let secs = timeout_ms.saturating_add(999) / 1000;
    let wrapped = with_remote_watchdog(command, secs.max(1));
    format!("exec sh -c {}", shell_single_quote(&wrapped))
}

fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Executes a bounded SSH command with open timeout, run timeout, output byte
/// limit, cancellation, abandoned-open fencing, SIGKILL termination, and
/// relay-safe exit+EOF settlement.
pub async fn execute_bounded_ssh_command<T, S, OpenFut>(
    transport: &T,
    disconnect_rx: Option<watch::Receiver<bool>>,
    abandoned_exec_opens: &Arc<AtomicUsize>,
    command: &str,
    options: BoundedExecOptions,
    open_stream: OpenFut,
) -> Result<BoundedExecOutput, BoundedExecError>
where
    T: InvalidatableTransport + ?Sized,
    S: BoundedExecStream + 'static,
    OpenFut: Future<Output = Result<S, String>> + Send + 'static,
{
    if abandoned_exec_opens.load(Ordering::Acquire) > 0 {
        return Err(BoundedExecError {
            code: CODE_EXEC_OPEN_PENDING,
            aborted_in_flight: false,
            message: "SSH exec channel open still pending on this connection".to_string(),
            is_abort: false,
            is_timeout: false,
        });
    }

    if options.cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        return Err(BoundedExecError {
            code: CODE_EXEC_ABORTED,
            aborted_in_flight: false,
            message: "SSH command was aborted".to_string(),
            is_abort: true,
            is_timeout: false,
        });
    }

    let opening_timeout = options.opening_timeout.max(Duration::from_millis(1));
    let run_timeout = options.run_timeout.max(Duration::from_millis(1));
    let max_output_bytes = options.max_output_bytes.max(1);

    let abandoned_inc = Arc::clone(abandoned_exec_opens);
    let abandoned_dec = Arc::clone(abandoned_exec_opens);
    let mut open_opts = BoundedChannelOpenOptions {
        label: "SSH exec channel open".to_string(),
        timeout: opening_timeout,
        timeout_code: CODE_EXEC_OPEN_TIMEOUT,
        cancel: options.cancel.clone(),
        invalidate_on_timeout: options.invalidate_on_open_timeout,
        invalidate_on_abort: options.invalidate_transport_on_abort,
        on_abandoned_open: Some(Arc::new(move || {
            abandoned_inc.fetch_add(1, Ordering::AcqRel);
        })),
        on_abandoned_open_settled: Some(Arc::new(move || {
            abandoned_dec.fetch_sub(1, Ordering::AcqRel);
        })),
    };
    open_opts.timeout = opening_timeout;

    let mut stream = open_bounded_ssh_channel(
        transport,
        disconnect_rx,
        open_opts,
        open_stream,
        |mut late: S| async move {
            late.terminate().await;
        },
    )
    .await
    .map_err(|e| BoundedExecError {
        code: if e.is_abort {
            CODE_EXEC_ABORTED
        } else if e.is_timeout {
            CODE_EXEC_OPEN_TIMEOUT
        } else {
            e.code
        },
        message: e.message,
        is_abort: e.is_abort,
        aborted_in_flight: false,
        is_timeout: e.is_timeout,
    })?;

    if options.cancel.as_ref().is_some_and(CancellationToken::is_cancelled) {
        stream.terminate().await;
        return Err(BoundedExecError {
            code: CODE_EXEC_ABORTED,
            aborted_in_flight: false,
            message: "SSH command was aborted".to_string(),
            is_abort: true,
            is_timeout: false,
        });
    }

    if let Err(err) = stream.start_exec(command, options.stdin.as_deref()).await {
        stream.terminate().await;
        return Err(BoundedExecError {
            code: "SSH_EXEC_START_FAILED",
            aborted_in_flight: false,
            message: err,
            is_abort: false,
            is_timeout: false,
        });
    }

    let mut stdout_buf: Vec<u8> = Vec::new();
    let mut stderr_buf: Vec<u8> = Vec::new();
    let mut output_bytes: usize = 0;

    let mut exit_seen = false;
    let mut exit_code: Option<i32> = None;
    let mut exit_signal: Option<String> = None;
    let mut stdout_ended = false;
    let mut stderr_ended = false;

    let run_deadline = tokio::time::Instant::now() + run_timeout;

    let outcome: Result<(), BoundedExecError> = loop {
        let cancel_fut = async {
            match &options.cancel {
                Some(token) => token.cancelled().await,
                None => std::future::pending().await,
            }
        };

        tokio::select! {
            biased;
            _ = cancel_fut => {
                stream.terminate().await;
                break Err(BoundedExecError {
                    code: CODE_EXEC_ABORTED,
                    aborted_in_flight: !exit_seen,
                    message: "SSH command was aborted".to_string(),
                    is_abort: true,
                    is_timeout: false,
                });
            }
            _ = tokio::time::sleep_until(run_deadline) => {
                stream.terminate().await;
                break Err(BoundedExecError {
                    code: CODE_EXEC_RUN_TIMEOUT,
                    aborted_in_flight: false,
                    message: format!("SSH command execution timed out after {} ms", run_timeout.as_millis()),
                    is_abort: false,
                    is_timeout: true,
                });
            }
            ev = stream.next_event() => {
                match ev {
                    None => {
                        break Ok(());
                    }
                    Some(ExecStreamEvent::Stdout(chunk)) => {
                        if !options.discard_stdout {
                            if output_bytes.saturating_add(chunk.len()) > max_output_bytes {
                                stream.terminate().await;
                                break Err(BoundedExecError {
                                    code: CODE_EXEC_OUTPUT_LIMIT,
                                    aborted_in_flight: false,
                                    message: format!("SSH command output exceeded {max_output_bytes} bytes"),
                                    is_abort: false,
                                    is_timeout: false,
                                });
                            }
                            output_bytes += chunk.len();
                            stdout_buf.extend_from_slice(&chunk);
                        }
                    }
                    Some(ExecStreamEvent::Stderr(chunk)) => {
                        if output_bytes.saturating_add(chunk.len()) > max_output_bytes {
                            stream.terminate().await;
                            break Err(BoundedExecError {
                                code: CODE_EXEC_OUTPUT_LIMIT,
                                aborted_in_flight: false,
                                message: format!("SSH command output exceeded {max_output_bytes} bytes"),
                                is_abort: false,
                                is_timeout: false,
                            });
                        }
                        output_bytes += chunk.len();
                        stderr_buf.extend_from_slice(&chunk);
                    }
                    Some(ExecStreamEvent::ExitStatus(code)) => {
                        exit_seen = true;
                        exit_code = Some(code);
                        if exit_seen && stdout_ended && stderr_ended {
                            stream.terminate().await;
                            break Ok(());
                        }
                    }
                    Some(ExecStreamEvent::ExitSignal { signal_name, error_message }) => {
                        exit_seen = true;
                        exit_signal = Some(signal_name.clone());
                        if options.require_exit_status {
                            stream.terminate().await;
                            break Err(BoundedExecError {
                                code: "SSH_EXEC_SIGNALED",
                                aborted_in_flight: false,
                                message: format!("Command ended with {signal_name}: {error_message}"),
                                is_abort: false,
                                is_timeout: false,
                            });
                        }
                        if exit_seen && stdout_ended && stderr_ended {
                            stream.terminate().await;
                            break Ok(());
                        }
                    }
                    Some(ExecStreamEvent::StdoutEof) => {
                        stdout_ended = true;
                        if exit_seen && stdout_ended && stderr_ended {
                            stream.terminate().await;
                            break Ok(());
                        }
                    }
                    Some(ExecStreamEvent::StderrEof) => {
                        stderr_ended = true;
                        if exit_seen && stdout_ended && stderr_ended {
                            stream.terminate().await;
                            break Ok(());
                        }
                    }
                    Some(ExecStreamEvent::ChannelEof) => {
                        // RFC 4254 CHANNEL_EOF closes both data and extended-data streams.
                        stdout_ended = true;
                        stderr_ended = true;
                        if exit_seen {
                            stream.terminate().await;
                            break Ok(());
                        }
                    }
                    Some(ExecStreamEvent::Close(code)) => {
                        if let Some(c) = code {
                            exit_code = Some(c);
                        }
                        break Ok(());
                    }
                    Some(ExecStreamEvent::Failure(msg)) | Some(ExecStreamEvent::Error(msg)) => {
                        stream.terminate().await;
                        break Err(BoundedExecError {
                            code: "SSH_EXEC_STREAM_ERROR",
                            aborted_in_flight: false,
                            message: msg,
                            is_abort: false,
                            is_timeout: false,
                        });
                    }
                }
            }
        }
    };

    outcome?;

    if options.require_exit_status && exit_code.is_none() {
        return Err(BoundedExecError {
            code: "SSH_EXEC_MISSING_EXIT_STATUS",
            aborted_in_flight: false,
            message: "Remote shell closed without reporting its result".to_string(),
            is_abort: false,
            is_timeout: false,
        });
    }

    Ok(BoundedExecOutput {
        stdout: String::from_utf8_lossy(&stdout_buf).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_buf).into_owned(),
        exit_code,
        exit_signal,
    })
}


#[cfg(test)]
#[path = "bounded_exec_tests.rs"]
mod tests;
