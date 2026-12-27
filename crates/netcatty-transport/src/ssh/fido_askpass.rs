use super::*;
use crate::types::FidoRecoveryReason;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio_util::sync::CancellationToken;

/// macOS `sockaddr_un.sun_path` is 104 bytes including NUL terminator (`fidoAskpass.cjs:26`).
#[cfg(unix)]
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 103;

#[cfg_attr(unix, allow(dead_code))]
pub(super) async fn respond<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    events_tx: async_channel::Sender<TransportEvent>,
    session_id: String,
    key_label: String,
    cancel: CancellationToken,
) {
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half.take(4096));
    let mut prompt_line = String::new();
    let read = tokio::select! {
        _ = cancel.cancelled() => return,
        res = reader.read_line(&mut prompt_line) => res,
    };
    if !matches!(read, Ok(1..)) {
        return;
    }
    let prompt_text = prompt_line.trim().to_string();
    let kind = classify_askpass_prompt(&prompt_text);
    let request_id = format!("fido-askpass-{}", Uuid::new_v4());
    match kind {
        FidoPromptKind::Pin => {
            let (tx, rx) = async_channel::bounded::<Option<String>>(1);
            let _ = events_tx
                .send(TransportEvent::Prompt(AuthPrompt::FidoPrompt {
                    request_id: request_id.clone(),
                    session_id,
                    kind: FidoPromptKind::Pin,
                    title: Some("Security key PIN".into()),
                    message: Some(if prompt_text.is_empty() {
                        "Enter the PIN for your security key to continue.".into()
                    } else {
                        prompt_text
                    }),
                    key_name: Some(key_label),
                    notification_only: false,
                    reason: FidoRecoveryReason::Failed,
                    allow_password_fallback: false,
                    respond: tx,
                }))
                .await;
            let reply = tokio::select! {
                _ = cancel.cancelled() => None,
                r = rx.recv() => r.ok().flatten(),
            };
            let _ = events_tx
                .send(TransportEvent::ClearPrompt { request_id })
                .await;
            if let Some(pin) = reply {
                let _ = write_half.write_all(b"OK:").await;
                let _ = write_half.write_all(pin.as_bytes()).await;
                let _ = write_half.write_all(b"\n").await;
            }
        }
        FidoPromptKind::Touch | FidoPromptKind::Confirm | FidoPromptKind::Recovery => {
            let (cancel_tx, cancel_rx) = async_channel::bounded::<()>(1);
            let _ = events_tx
                .send(TransportEvent::Prompt(AuthPrompt::FidoTouch {
                    request_id: request_id.clone(),
                    session_id,
                    message: if prompt_text.is_empty() {
                        format!("Touch your security key ({key_label}) to confirm your identity.")
                    } else {
                        prompt_text
                    },
                    cancel: cancel_tx,
                }))
                .await;
            let _ = write_half.write_all(b"OK:\n").await;
            let _ = write_half.shutdown().await;
            let wait_cancel = async {
                if cancel_rx.recv().await.is_err() {
                    std::future::pending::<()>().await
                }
            };
            tokio::select! {
                _ = cancel.cancelled() => {}
                _ = wait_cancel => { cancel.cancel(); }
            }
            let _ = events_tx
                .send(TransportEvent::ClearPrompt { request_id })
                .await;
        }
    }
}

/// Reusable Unix FIDO2 `SSH_ASKPASS` IPC server shared by OpenSSH `ssh-agent` / `ssh-add`
/// (`ssh/fido.rs`) and `ssh-keygen -t ed25519-sk|ecdsa-sk` (`vault_runtime/key_ops.rs`).
///
/// - Stages inside `netcatty_temp_dir()` when socket paths fit within `MAX_UNIX_SOCKET_PATH_BYTES`
///   (103 bytes), falling back to `/tmp/nc-fa-*` otherwise.
/// - Enforces `0700` directory, `0600` Unix socket + FIFO, and `0700` POSIX `/bin/sh` helper script
///   with zero `python3` requirement (`11b2-016`, `11b2-053`).
#[cfg(unix)]
pub struct FidoAskpassServer {
    temp_dir: tempfile::TempDir,
    script_path: std::path::PathBuf,
    socket_path: std::path::PathBuf,
    fifo_path: std::path::PathBuf,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    active_pin_senders: Arc<Mutex<Vec<async_channel::Sender<Option<String>>>>>,
    active_touch_senders: Arc<Mutex<Vec<async_channel::Sender<()>>>>,
    cancel_token: CancellationToken,
}

#[cfg(unix)]
impl FidoAskpassServer {
    pub fn start(
        events_tx: async_channel::Sender<TransportEvent>,
        session_id: String,
        key_label: String,
    ) -> Result<Self, TransportError> {
        use std::io::{BufRead, BufReader as StdBufReader, Read as _, Write as _};
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        use std::os::unix::net::UnixListener as StdUnixListener;
        use std::sync::atomic::{AtomicBool, Ordering};

        let temp_dir = stage_askpass_temp_dir().map_err(|e| {
            TransportError::Auth(format!("failed to stage FIDO askpass temp dir: {e}"))
        })?;
        let dir = temp_dir.path().to_path_buf();
        let socket_path = dir.join("a.sock");
        let fifo_path = dir.join("req.fifo");

        let listener = StdUnixListener::bind(&socket_path).map_err(|e| {
            TransportError::Auth(format!("failed to bind FIDO askpass socket: {e}"))
        })?;
        std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600)).map_err(
            |e| TransportError::Auth(format!("failed to chmod FIDO askpass socket: {e}")),
        )?;

        create_fifo(&fifo_path, 0o600)
            .map_err(|e| TransportError::Auth(format!("failed to create FIDO askpass FIFO: {e}")))?;
        let _ = std::fs::set_permissions(&fifo_path, std::fs::Permissions::from_mode(0o600));

        let script_path = write_posix_askpass_script(&dir).map_err(|e| {
            TransportError::Auth(format!("failed to write FIDO askpass helper: {e}"))
        })?;

        let cancelled = Arc::new(AtomicBool::new(false));
        let active_pin_senders: Arc<Mutex<Vec<async_channel::Sender<Option<String>>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let active_touch_senders: Arc<Mutex<Vec<async_channel::Sender<()>>>> =
            Arc::new(Mutex::new(Vec::new()));
        let cancel_token = CancellationToken::new();

        // Thread 1: Unix domain socket listener (supports direct Unix-socket clients).
        {
            let cancelled = Arc::clone(&cancelled);
            let events_tx = events_tx.clone();
            let session_id = session_id.clone();
            let key_label = key_label.clone();
            let pin_senders = Arc::clone(&active_pin_senders);
            let touch_senders = Arc::clone(&active_touch_senders);
            let cancel_token = cancel_token.clone();
            let _ = std::thread::Builder::new()
                .name("nc-fido-askpass-sock".into())
                .spawn(move || {
                    for conn in listener.incoming() {
                        if cancelled.load(Ordering::Acquire) {
                            break;
                        }
                        let Ok(mut stream) = conn else { break };
                        let cancelled = Arc::clone(&cancelled);
                        let events_tx = events_tx.clone();
                        let session_id = session_id.clone();
                        let key_label = key_label.clone();
                        let pin_senders = Arc::clone(&pin_senders);
                        let touch_senders = Arc::clone(&touch_senders);
                        let cancel_token = cancel_token.clone();
                        let _ = std::thread::spawn(move || {
                            let mut prompt_line = String::new();
                            if let Ok(mut reader_stream) = stream.try_clone() {
                                let mut reader = StdBufReader::new((&mut reader_stream).take(4096));
                                if !matches!(reader.read_line(&mut prompt_line), Ok(1..)) {
                                    return;
                                }
                            } else {
                                return;
                            }
                            let prompt_text = prompt_line.trim().to_string();
                            handle_prompt_blocking(
                                prompt_text,
                                &events_tx,
                                &session_id,
                                &key_label,
                                &cancelled,
                                &cancel_token,
                                &pin_senders,
                                &touch_senders,
                                |reply| {
                                    if let Some(val) = reply {
                                        let _ = stream.write_all(b"OK:");
                                        let _ = stream.write_all(val.as_bytes());
                                        let _ = stream.write_all(b"\n");
                                    }
                                    let _ = stream.flush();
                                    let _ = stream.shutdown(std::net::Shutdown::Write);
                                },
                            );
                        });
                    }
                });
        }

        // Thread 2: Pure POSIX FIFO listener (used by askpass.sh without requiring python3).
        {
            let fifo_file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(0)
                .open(&fifo_path)
                .map_err(|e| {
                    TransportError::Auth(format!("failed to open FIDO askpass FIFO: {e}"))
                })?;
            let dir_for_fifo = dir.clone();
            let cancelled = Arc::clone(&cancelled);
            let events_tx = events_tx.clone();
            let session_id = session_id.clone();
            let key_label = key_label.clone();
            let pin_senders = Arc::clone(&active_pin_senders);
            let touch_senders = Arc::clone(&active_touch_senders);
            let cancel_token = cancel_token.clone();
            let _ = std::thread::Builder::new()
                .name("nc-fido-askpass-fifo".into())
                .spawn(move || {
                    let mut reader = StdBufReader::new(fifo_file);
                    let mut line = String::new();
                    loop {
                        line.clear();
                        match reader.read_line(&mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {}
                        }
                        if cancelled.load(Ordering::Acquire) {
                            break;
                        }
                        let req_id = line.trim().to_string();
                        if req_id.is_empty() || req_id == "STOP" {
                            break;
                        }
                        if !req_id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            continue;
                        }
                        let req_path = dir_for_fifo.join(format!("q.{req_id}"));
                        let res_path = dir_for_fifo.join(format!("r.{req_id}"));
                        let prompt_text = std::fs::read_to_string(&req_path)
                            .unwrap_or_default()
                            .trim()
                            .to_string();
                        let _ = std::fs::remove_file(&req_path);

                        let cancelled = Arc::clone(&cancelled);
                        let events_tx = events_tx.clone();
                        let session_id = session_id.clone();
                        let key_label = key_label.clone();
                        let pin_senders = Arc::clone(&pin_senders);
                        let touch_senders = Arc::clone(&touch_senders);
                        let cancel_token = cancel_token.clone();
                        let _ = std::thread::spawn(move || {
                            handle_prompt_blocking(
                                prompt_text,
                                &events_tx,
                                &session_id,
                                &key_label,
                                &cancelled,
                                &cancel_token,
                                &pin_senders,
                                &touch_senders,
                                |reply| {
                                    if let Ok(mut out) = std::fs::OpenOptions::new()
                                        .write(true)
                                        .open(&res_path)
                                    {
                                        match reply {
                                            Some(val) => {
                                                let _ = out.write_all(b"OK:");
                                                let _ = out.write_all(val.as_bytes());
                                                let _ = out.write_all(b"\n");
                                            }
                                            None => {
                                                let _ = out.write_all(b"ERR\n");
                                            }
                                        }
                                        let _ = out.flush();
                                    }
                                },
                            );
                        });
                    }
                });
        }

        Ok(Self {
            temp_dir,
            script_path,
            socket_path,
            fifo_path,
            cancelled,
            active_pin_senders,
            active_touch_senders,
            cancel_token,
        })
    }

    pub fn dir(&self) -> &std::path::Path {
        self.temp_dir.path()
    }

    pub fn script_path(&self) -> &std::path::Path {
        &self.script_path
    }

    pub fn socket_path(&self) -> &std::path::Path {
        &self.socket_path
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel_token.clone()
    }

    pub fn apply_std_env(&self, cmd: &mut std::process::Command) {
        cmd.env("SSH_ASKPASS", &self.script_path)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "netcatty-fido:0");
    }

    pub fn apply_tokio_env(&self, cmd: &mut tokio::process::Command) {
        cmd.env("SSH_ASKPASS", &self.script_path)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "netcatty-fido:0");
    }

    pub fn cancel(&self) {
        use std::io::Write as _;
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::sync::atomic::Ordering;

        if self.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        self.cancel_token.cancel();
        for tx in self.active_pin_senders.lock().drain(..) {
            let _ = tx.try_send(None);
            tx.close();
        }
        for tx in self.active_touch_senders.lock().drain(..) {
            let _ = tx.try_send(());
            tx.close();
        }
        // Wake both listener threads so they exit promptly without busy-waiting.
        let _ = StdUnixStream::connect(&self.socket_path);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .write(true)
            .open(&self.fifo_path)
        {
            let _ = f.write_all(b"STOP\n");
        }
    }
}

#[cfg(unix)]
impl Drop for FidoAskpassServer {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
fn handle_prompt_blocking(
    prompt_text: String,
    events_tx: &async_channel::Sender<TransportEvent>,
    session_id: &str,
    key_label: &str,
    cancelled: &Arc<std::sync::atomic::AtomicBool>,
    cancel_token: &CancellationToken,
    pin_senders: &Arc<Mutex<Vec<async_channel::Sender<Option<String>>>>>,
    touch_senders: &Arc<Mutex<Vec<async_channel::Sender<()>>>>,
    write_reply: impl FnOnce(Option<&str>),
) {
    use std::sync::atomic::Ordering;

    if cancelled.load(Ordering::Acquire) {
        write_reply(None);
        return;
    }
    let kind = classify_askpass_prompt(&prompt_text);
    let request_id = format!("fido-askpass-{}", Uuid::new_v4());
    match kind {
        FidoPromptKind::Pin => {
            let (tx, rx) = async_channel::bounded::<Option<String>>(1);
            pin_senders.lock().push(tx.clone());
            let sent = events_tx.send_blocking(TransportEvent::Prompt(AuthPrompt::FidoPrompt {
                request_id: request_id.clone(),
                session_id: session_id.to_string(),
                kind: FidoPromptKind::Pin,
                title: Some("Security key PIN".into()),
                message: Some(if prompt_text.is_empty() {
                    "Enter the PIN for your security key to continue.".into()
                } else {
                    prompt_text
                }),
                key_name: Some(key_label.to_string()),
                notification_only: false,
                reason: FidoRecoveryReason::Failed,
                allow_password_fallback: false,
                respond: tx,
            }));
            let reply = if sent.is_ok() && !cancelled.load(Ordering::Acquire) {
                rx.recv_blocking().ok().flatten()
            } else {
                None
            };
            let _ = events_tx.send_blocking(TransportEvent::ClearPrompt { request_id });
            write_reply(reply.as_deref());
        }
        FidoPromptKind::Touch | FidoPromptKind::Confirm | FidoPromptKind::Recovery => {
            let (cancel_tx, cancel_rx) = async_channel::bounded::<()>(1);
            touch_senders.lock().push(cancel_tx.clone());
            let _ = events_tx.send_blocking(TransportEvent::Prompt(AuthPrompt::FidoTouch {
                request_id: request_id.clone(),
                session_id: session_id.to_string(),
                message: if prompt_text.is_empty() {
                    format!("Touch your security key ({key_label}) to confirm your identity.")
                } else {
                    prompt_text
                },
                cancel: cancel_tx,
            }));
            // Immediately release OpenSSH so it can wait for the physical touch.
            write_reply(Some(""));
            if cancel_rx.recv_blocking().is_ok() && !cancelled.load(Ordering::Acquire) {
                cancel_token.cancel();
            }
            let _ = events_tx.send_blocking(TransportEvent::ClearPrompt { request_id });
        }
    }
}

#[cfg(unix)]
fn create_fifo(path: &std::path::Path, mode: libc::mode_t) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "FIFO path contains NUL")
    })?;
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), mode) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(unix)]
pub(crate) fn stage_askpass_temp_dir() -> std::io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;

    if let Ok(managed) = crate::local_pty::safe_netcatty_temp_dir() {
        if let Ok(dir) = tempfile::Builder::new()
            .prefix("nc-fa-")
            .tempdir_in(&managed)
        {
            let longest_sock = dir.path().join("agent.sock");
            if longest_sock.as_os_str().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
                std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
                return Ok(dir);
            }
            // Managed path exceeds Unix sun_path limit; drop and fall back to /tmp/nc-fa-*.
            drop(dir);
        }
    }

    let fallback = tempfile::Builder::new()
        .prefix("nc-fa-")
        .tempdir_in("/tmp")
        .or_else(|_| tempfile::Builder::new().prefix("nc-fa-").tempdir())?;
    std::fs::set_permissions(fallback.path(), std::fs::Permissions::from_mode(0o700))?;
    Ok(fallback)
}

#[cfg(unix)]
fn write_posix_askpass_script(dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let script_path = dir.join("askpass.sh");
    let dir_escaped = dir.to_string_lossy().replace('\'', "'\\''");
    let script = format!(
        r#"#!/bin/sh
umask 077
DIR='{dir_escaped}'
ID="$$"
REQ="$DIR/q.$ID"
RES="$DIR/r.$ID"
trap 'rm -f "$REQ" "$RES"' EXIT HUP INT TERM
mkfifo "$RES" || exit 1
printf '%s' "$1" > "$REQ" || exit 1
printf '%s\n' "$ID" > "$DIR/req.fifo" || exit 1
IFS= read -r STATUS < "$RES" || exit 1
case "$STATUS" in
  OK:*)
    printf '%s\n' "${{STATUS#OK:}}"
    exit 0
    ;;
  *)
    exit 1
    ;;
esac
"#
    );
    std::fs::write(&script_path, script)?;
    std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700))?;
    Ok(script_path)
}
