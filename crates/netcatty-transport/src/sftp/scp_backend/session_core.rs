use super::*;

/// 15s bounded probe timeout matching official `SCP_PROBE_TIMEOUT_MS` (`openConnection.cjs:16`).
pub const SCP_PROBE_TIMEOUT_MS: u64 = 15_000;

/// 256 KiB upload write chunk size matching official `scpBackend.cjs:589-643`.
pub const SCP_UPLOAD_CHUNK_BYTES: usize = 256 * 1024;

// Linux AT_FDCWD = -100 and RENAME_NOREPLACE = 1. Keep all paths in argv.
pub(super) const SCP_RENAME_EXCLUSIVE: &str = r#"import errno, os, sys
if sys.platform != 'linux':
    sys.exit(70)
try:
    import ctypes
    rename = ctypes.CDLL(None, use_errno=True).renameat2
except (ImportError, AttributeError, OSError):
    sys.exit(70)
rename.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
rename.restype = ctypes.c_int
if rename(-100, os.fsencode(sys.argv[1]), -100, os.fsencode(sys.argv[2]), 1) == 0:
    sys.exit(0)
error = ctypes.get_errno()
print(os.strerror(error), file=sys.stderr)
if error in (errno.ENOSYS, errno.EOPNOTSUPP, errno.EXDEV):
    sys.exit(71)
if error == errno.EEXIST:
    sys.exit(72)
if error == errno.ENOENT:
    sys.exit(73)
if error in (errno.EPERM, errno.EACCES):
    sys.exit(74)
sys.exit(75)"#;

/// Active negotiated file protocol (`openConnection.cjs:964-1615`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveFileProtocol {
    Sftp,
    Scp,
}

impl ActiveFileProtocol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::Scp => "scp",
        }
    }
}

/// Options controlling `open_sftp_or_scp` (`openConnection.cjs:1562-1615`).
#[derive(Debug, Clone)]
pub struct SftpOpenOptions {
    pub protocol: FileProtocolPreference,
    pub sudo: bool,
    pub sudo_password: Option<Zeroizing<String>>,
    pub single_channel_ssh: bool,
    pub encoding: SftpFilenameEncoding,
}

impl Default for SftpOpenOptions {
    fn default() -> Self {
        Self {
            protocol: FileProtocolPreference::Auto,
            sudo: false,
            sudo_password: None,
            single_channel_ssh: false,
            encoding: SftpFilenameEncoding::Auto,
        }
    }
}

/// Open an SFTP or SCP session on an authenticated SSH connection following official
/// `openConnection.cjs:1562-1615` rules:
/// - Rejects contradictory `{ sudo: true, protocol: Scp }` upfront (`11c1-126`).
/// - When `sudo == true`, opens elevated SFTP only and NEVER downgrades to SFTP/SCP (`11c1-125`).
/// - When `protocol == Scp`, activates SCP mode (`11c1-117`).
/// - When `protocol == Sftp`, opens SFTP subsystem only (`11c1-130`).
/// - When `protocol == Auto`, tries SFTP first and falls back to SCP unless `single_channel_ssh`
///   is active (`11c1-130`, `11c1-133`).
pub async fn open_sftp_or_scp(
    ssh_conn: Arc<SshClientConnection>,
    options: SftpOpenOptions,
) -> Result<(Arc<dyn SftpSession>, ActiveFileProtocol), TransportError> {
    if options.protocol == FileProtocolPreference::Scp && options.sudo {
        return Err(TransportError::Protocol(
            "Sudo Mode is not supported with File Protocol set to SCP. Disable Sudo Mode or use Auto/SFTP."
                .into(),
        ));
    }

    use crate::ssh::pool::LeaseKind;

    let connection = ssh_conn.clone();
    let single_channel_ssh = options.single_channel_ssh || connection.server_requires_single_channel();
    let pending = connection.channel_lease(LeaseKind::Sftp, false)?;
    let register = !options.sudo && !single_channel_ssh && connection.can_register_shared_channel();
    let ready = move || match pending {
        Some(held) => Ok(Some(held)),
        None => connection.channel_lease(LeaseKind::Sftp, register),
    };

    if options.sudo {
        let session = RusshSftpSession::open_elevated(
            ssh_conn,
            options.encoding,
            options.sudo_password,
        )
        .await?;
        return Ok((Arc::new(session.with_pool_lease(ready()?)), ActiveFileProtocol::Sftp));
    }

    match options.protocol {
        FileProtocolPreference::Scp => {
            let session = ScpSftpSession::open(ssh_conn, options.encoding).await?;
            Ok((Arc::new(session.with_pool_lease(ready()?)), ActiveFileProtocol::Scp))
        }
        FileProtocolPreference::Sftp => {
            let session = RusshSftpSession::open(ssh_conn, options.encoding).await?;
            Ok((Arc::new(session.with_pool_lease(ready()?)), ActiveFileProtocol::Sftp))
        }
        FileProtocolPreference::Auto => {
            match RusshSftpSession::open(Arc::clone(&ssh_conn), options.encoding).await {
                Ok(session) => Ok((Arc::new(session.with_pool_lease(ready()?)), ActiveFileProtocol::Sftp)),
                Err(sftp_err) => {
                    if single_channel_ssh {
                        return Err(TransportError::Unsupported(format!(
                            "SFTP subsystem unavailable ({sftp_err}). This host is configured for single-channel SSH, so SCP fallback is disabled."
                        )));
                    }
                    let session = ScpSftpSession::open(ssh_conn, options.encoding).await?;
                    Ok((Arc::new(session.with_pool_lease(ready()?)), ActiveFileProtocol::Scp))
                }
            }
        }
    }
}

/// Real SCP-mode file backend (`scp -f` / `scp -t` + POSIX/BusyBox shell commands)
/// implementing `SftpSession` over an authenticated `SshClientConnection`.
pub struct ScpSftpSession {
    pub(super) pool_lease: Arc<parking_lot::Mutex<Option<crate::ssh::SshChannelLease>>>,
    pub(super) ssh_conn: Arc<SshClientConnection>,
    pub(super) disconnect_rx: watch::Receiver<bool>,
    pub(super) encoding: FilenameEncodingDetector,
    pub(super) closed: Arc<AtomicBool>,
    /// Cancelling this token aborts all active SCP streams on `close()` without closing
    /// the shared underlying `SshClientConnection` (`11c1-114`).
    pub(super) session_cancel: CancellationToken,
}

impl ScpSftpSession {
    pub(super) fn with_pool_lease(mut self, lease: Option<crate::ssh::SshChannelLease>) -> Self {
        self.pool_lease = Arc::new(parking_lot::Mutex::new(lease));
        self
    }


    /// Activate SCP mode on `ssh_conn`, running the bounded 15s shell + `scp` binary probe
    /// (`openConnection.cjs:112-162`, `11c1-117`).
    pub async fn open(
        ssh_conn: Arc<SshClientConnection>,
        encoding: SftpFilenameEncoding,
    ) -> Result<Self, TransportError> {
        let session = Self::new_unprobed(ssh_conn, encoding);
        session
            .probe_remote_scp(Duration::from_millis(SCP_PROBE_TIMEOUT_MS))
            .await?;
        Ok(session)
    }

    /// Construct an `ScpSftpSession` without probing (used by tests or already-probed transports).
    pub fn new_unprobed(
        ssh_conn: Arc<SshClientConnection>,
        encoding: SftpFilenameEncoding,
    ) -> Self {
        let disconnect_rx = ssh_conn.subscribe_disconnect();
        Self {
            pool_lease: Arc::default(),
            ssh_conn,
            disconnect_rx,
            encoding: FilenameEncodingDetector::new(encoding),
            closed: Arc::default(),
            session_cancel: CancellationToken::new(),
        }
    }

    pub fn current_charset(&self) -> ResolvedCharset {
        self.encoding.current()
    }

    pub(super) fn encoding_name(&self) -> &'static str {
        self.encoding.current().as_str()
    }

    pub(super) fn check_connected(&self) -> Result<(), TransportError> {
        if self.closed.load(Ordering::Acquire) || self.ssh_conn.is_disconnected() {
            return Err(TransportError::Io("SCP transport disconnected".into()));
        }
        Ok(())
    }

    pub(super) async fn exec_shell(
        &self,
        command: &str,
        run_timeout_ms: u64,
        cancel: Option<CancellationToken>,
    ) -> Result<ExecOutput, TransportError> {
        self.check_connected()?;
        let child_cancel = self.session_cancel.child_token();
        if let Some(ext) = cancel {
            let link = child_cancel.clone();
            tokio::spawn(async move {
                ext.cancelled().await;
                link.cancel();
            });
        }
        self.ssh_conn
            .exec_one_shot_with_options(
                command,
                ExecOneShotOptions {
                    opening_timeout_ms: Some(SCP_PROBE_TIMEOUT_MS),
                    run_timeout_ms: Some(run_timeout_ms),
                    cancel: Some(child_cancel),
                    guard_single_channel_ssh: false,
                    ..ExecOneShotOptions::default()
                },
            )
            .await
    }

    pub(super) async fn run_or_throw(
        &self,
        command: &str,
        run_timeout_ms: u64,
        cancel: Option<CancellationToken>,
    ) -> Result<ExecOutput, TransportError> {
        let out = self.exec_shell(command, run_timeout_ms, cancel).await?;
        if out.exit_code != 0 {
            let msg = out.stderr.trim();
            let detail = if !msg.is_empty() {
                msg.to_string()
            } else {
                out.stdout.trim().to_string()
            };
            return Err(TransportError::Io(if detail.is_empty() {
                format!("SCP shell command failed (exit {})", out.exit_code)
            } else {
                format!("SCP shell command failed (exit {}): {detail}", out.exit_code)
            }));
        }
        Ok(out)
    }

    /// Bounded 15s shell (`homeDir` -> `pwd`) + `command -v scp || which scp` probe (`11c1-117`).
    pub(super) async fn probe_remote_scp(&self, timeout: Duration) -> Result<(), TransportError> {
        let probe_cancel = self.session_cancel.child_token();
        let fut = async {
            if self.home_dir().await.is_err() {
                let pwd = self
                    .exec_shell("pwd", timeout.as_millis() as u64, Some(probe_cancel.clone()))
                    .await?;
                if pwd.exit_code != 0 || pwd.stdout.trim().is_empty() {
                    return Err(TransportError::Protocol(
                        "SCP mode shell probe failed".into(),
                    ));
                }
            }
            let scp_probe = self
                .exec_shell(
                    "command -v scp >/dev/null 2>&1 || which scp >/dev/null 2>&1",
                    timeout.as_millis() as u64,
                    Some(probe_cancel.clone()),
                )
                .await?;
            if scp_probe.exit_code != 0 {
                return Err(TransportError::Unsupported(
                    "SCP binary not available on remote host (command -v scp failed)".into(),
                ));
            }
            Ok(())
        };

        match tokio::time::timeout(timeout, fut).await {
            Ok(res) => res,
            Err(_) => {
                probe_cancel.cancel();
                Err(TransportError::Timeout(format!(
                    "SCP mode probe timed out after {}ms",
                    timeout.as_millis()
                )))
            }
        }
    }

    pub(super) async fn probe_symlink_target(&self, full_path: &str) -> Option<SftpEntryKind> {
        let enc = self.encoding_name();
        let Ok(q) = shell_quote_path(full_path, enc) else {
            return None;
        };
        let cmd = format!(
            "p={q}; if [ -d \"$p\" ]; then echo d; elif [ -e \"$p\" ]; then echo f; else echo b; fi"
        );
        let out = self.exec_shell(&cmd, 10_000, None).await.ok()?;
        match out.stdout.trim() {
            "d" => Some(SftpEntryKind::Directory),
            "f" => Some(SftpEntryKind::File),
            _ => None,
        }
    }

    /// Read a remote file into memory over `scp -f` while enforcing `max_bytes` on the
    /// SCP `Cmmmm <size> <name>` header BEFORE acknowledging the transfer (`11c1-105`, `11c1-110`).
    pub async fn read_bytes_bounded(
        &self,
        path: &str,
        max_bytes: u64,
        cancel: CancellationToken,
    ) -> Result<Vec<u8>, TransportError> {
        self.check_connected()?;
        let enc = self.encoding_name();
        let cmd = build_scp_source_command(path, enc)?;
        let mut ch = self.ssh_conn.open_session_channel().await?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        // Kick off scp -f with initial \0 ACK
        ch.data(&build_ack()[..])
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut parser = ScpSourceStreamParser::new(enc);
        let mut out = Vec::new();
        let mut stderr = String::new();
        let mut disc = self.disconnect_rx.clone();
        let mut got_file = false;
        let mut remote_exit: Option<u32> = None;

        let res: Result<(), TransportError> = async {
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = self.session_cancel.cancelled() => return Err(TransportError::Cancelled),
                    Ok(()) = disc.changed() => {
                        if *disc.borrow() {
                            return Err(TransportError::Io("SCP transport dropped during read".into()));
                        }
                    }
                    msg = ch.wait() => {
                        let Some(msg) = msg else { break; };
                        match msg {
                            ChannelMsg::Data { data } => {
                                let events = parser.feed(&data)?;
                                for ev in events {
                                    match ev {
                                        ScpStreamEvent::FileStart { size, .. } => {
                                            if size > max_bytes {
                                                return Err(TransportError::Protocol(format!(
                                                    "SFTP_READ_TOO_LARGE: file size {size} exceeds limit {max_bytes}"
                                                )));
                                            }
                                            got_file = true;
                                            out.reserve(size.min(1024 * 1024) as usize);
                                            ch.data(&build_ack()[..])
                                                .await
                                                .map_err(|e| TransportError::Io(e.to_string()))?;
                                        }
                                        ScpStreamEvent::FileData(chunk) => {
                                            if (out.len() as u64).saturating_add(chunk.len() as u64) > max_bytes {
                                                return Err(TransportError::Protocol(format!(
                                                    "SFTP_READ_TOO_LARGE: file stream exceeded limit {max_bytes}"
                                                )));
                                            }
                                            out.extend_from_slice(&chunk);
                                        }
                                        ScpStreamEvent::FileEnd { .. } => {
                                            ch.data(&build_ack()[..])
                                                .await
                                                .map_err(|e| TransportError::Io(e.to_string()))?;
                                        }
                                        ScpStreamEvent::Time(_)
                                        | ScpStreamEvent::Directory { .. }
                                        | ScpStreamEvent::EndDirectory => {
                                            ch.data(&build_ack()[..])
                                                .await
                                                .map_err(|e| TransportError::Io(e.to_string()))?;
                                        }
                                    }
                                }
                            }
                            ChannelMsg::ExtendedData { ext: 1, data } => {
                                if stderr.len() < 8192 {
                                    stderr.push_str(&String::from_utf8_lossy(&data));
                                }
                            }
                            ChannelMsg::ExitStatus { exit_status } => {
                                remote_exit = Some(exit_status);
                            }
                            ChannelMsg::Eof | ChannelMsg::Close => break,
                            _ => {}
                        }
                    }
                }
            }
            parser.finish()?;
            if !got_file {
                let err_msg = stderr.trim();
                return Err(TransportError::Io(if err_msg.is_empty() {
                    format!("SCP source exited ({remote_exit:?}) without sending a file")
                } else {
                    format!("SCP source failed: {err_msg}")
                }));
            }
            if let Some(code) = remote_exit.filter(|&c| c != 0) {
                return Err(TransportError::Io(format!(
                    "SCP source exited with status {code}: {}",
                    stderr.trim()
                )));
            }
            Ok(())
        }
        .await;

        let _ = ch.eof().await;
        let _ = ch.close().await;
        res?;
        Ok(out)
    }

    /// Wait for a single SCP ACK byte/message on `ch`, honoring cancellation & transport disconnect.
    pub(super) async fn wait_for_ack(
        &self,
        ch: &mut russh::Channel<russh::client::Msg>,
        ack_buf: &mut Vec<u8>,
        stderr: &mut String,
        cancel: &CancellationToken,
    ) -> Result<(), TransportError> {
        let mut disc = self.disconnect_rx.clone();
        loop {
            match consume_ack(ack_buf) {
                ScpAckStatus::Ok { consumed } => {
                    ack_buf.drain(..consumed);
                    return Ok(());
                }
                ScpAckStatus::Error { message, consumed } => {
                    ack_buf.drain(..consumed);
                    return Err(TransportError::Io(format!("SCP remote error: {message}")));
                }
                ScpAckStatus::Fatal { message, consumed } => {
                    ack_buf.drain(..consumed);
                    return Err(TransportError::Protocol(format!(
                        "SCP remote fatal error: {message}"
                    )));
                }
                ScpAckStatus::Incomplete => {}
            }

            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                _ = self.session_cancel.cancelled() => return Err(TransportError::Cancelled),
                Ok(()) = disc.changed() => {
                    if *disc.borrow() {
                        return Err(TransportError::Io("SCP transport dropped awaiting ACK".into()));
                    }
                }
                msg = ch.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) => {
                            ack_buf.extend_from_slice(&data);
                        }
                        Some(ChannelMsg::ExtendedData { ext: 1, data }) => {
                            if stderr.len() < 8192 {
                                stderr.push_str(&String::from_utf8_lossy(&data));
                            }
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) if exit_status != 0 => {
                            return Err(TransportError::Io(format!(
                                "SCP sink exited with status {exit_status}: {}",
                                stderr.trim()
                            )));
                        }
                        Some(ChannelMsg::Eof | ChannelMsg::Close) | None => {
                            return Err(TransportError::Io(format!(
                                "SCP sink closed while awaiting ACK: {}",
                                stderr.trim()
                            )));
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Stream an in-memory buffer to `remote_path` via `scp -t` in `<= 256 KiB` chunks
    /// (`scpBackend.cjs:589-643`, `11c1-106`, `11c1-108`).
    pub async fn upload_bytes(
        &self,
        remote_path: &str,
        mode: u32,
        data: &[u8],
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.check_connected()?;
        let enc = self.encoding_name();
        let parent = posix_parent_dir(remote_path)?;
        let basename = remote_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("");
        let header = build_file_control_line(mode, data.len() as u64, basename, enc)?;
        let cmd = build_scp_sink_command(&parent, enc)?;

        let mut ch = self.ssh_conn.open_session_channel().await?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut ack_buf = Vec::new();
        let mut stderr = String::new();

        let res: Result<u64, TransportError> = async {
            // 1. Initial sink ready ACK
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            // 2. Send `Cmmmm <size> <basename>\n` and await ACK
            ch.data(&header[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            // 3. Stream payload in <= 256 KiB chunks
            let mut sent = 0usize;
            while sent < data.len() {
                if cancel.is_cancelled() || self.session_cancel.is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                if self.ssh_conn.is_disconnected() {
                    return Err(TransportError::Io("SCP transport dropped during upload".into()));
                }
                let end = (sent + SCP_UPLOAD_CHUNK_BYTES).min(data.len());
                ch.data(&data[sent..end])
                    .await
                    .map_err(|e| TransportError::Io(e.to_string()))?;
                sent = end;
            }
            // 4. Trailing \0 byte and final ACK
            ch.data(&build_ack()[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            Ok(data.len() as u64)
        }
        .await;

        let _ = ch.eof().await;
        let _ = ch.close().await;
        res
    }

    /// Stream chunks from `chunk_rx` directly over `scp -t` with known `expected_size`
    /// without buffering the entire payload in RAM (`SFTP-02`).
    pub async fn upload_stream(
        &self,
        remote_path: &str,
        mode: u32,
        expected_size: u64,
        chunk_rx: async_channel::Receiver<Bytes>,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.check_connected()?;
        let enc = self.encoding_name();
        let parent = posix_parent_dir(remote_path)?;
        let basename = remote_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("");
        let header = build_file_control_line(mode, expected_size, basename, enc)?;
        let cmd = build_scp_sink_command(&parent, enc)?;

        let mut ch = self.ssh_conn.open_session_channel().await?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut ack_buf = Vec::new();
        let mut stderr = String::new();

        let res: Result<u64, TransportError> = async {
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            ch.data(&header[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;

            let mut total = 0u64;
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(TransportError::Cancelled),
                    _ = self.session_cancel.cancelled() => return Err(TransportError::Cancelled),
                    next = chunk_rx.recv() => {
                        let Ok(chunk) = next else { break; };
                        if chunk.is_empty() {
                            continue;
                        }
                        if self.ssh_conn.is_disconnected() {
                            return Err(TransportError::Io("SCP transport dropped during upload".into()));
                        }
                        let new_total = total.saturating_add(chunk.len() as u64);
                        if new_total > expected_size {
                            return Err(TransportError::Protocol(format!(
                                "SCP upload stream exceeded declared size ({new_total} > {expected_size})"
                            )));
                        }
                        let mut pos = 0usize;
                        while pos < chunk.len() {
                            if cancel.is_cancelled() || self.session_cancel.is_cancelled() {
                                return Err(TransportError::Cancelled);
                            }
                            let end = (pos + SCP_UPLOAD_CHUNK_BYTES).min(chunk.len());
                            ch.data(&chunk[pos..end])
                                .await
                                .map_err(|e| TransportError::Io(e.to_string()))?;
                            pos = end;
                        }
                        total = new_total;
                    }
                }
            }
            if total != expected_size {
                return Err(TransportError::Protocol(format!(
                    "SCP upload stream ended early ({total} < {expected_size} bytes)"
                )));
            }
            ch.data(&build_ack()[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            Ok(total)
        }
        .await;

        let _ = ch.eof().await;
        let _ = ch.close().await;
        res
    }

    /// Stream a local file directly over `scp -t` without loading it into memory
    /// (`scpBackend.cjs:385-587`, `11c1-107`).
    pub async fn upload_file(
        &self,
        local_path: &Path,
        remote_path: &str,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        self.check_connected()?;
        let meta = tokio::fs::metadata(local_path)
            .await
            .map_err(|e| TransportError::Io(format!("Cannot stat local file: {e}")))?;
        let declared_size = meta.len();
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o7777
        };
        #[cfg(not(unix))]
        let mode = 0o644u32;

        let parent = posix_parent_dir(remote_path)?;
        if parent != "/" {
            let _ = self.mkdir(&parent).await;
        }
        let enc = self.encoding_name();
        let basename = remote_path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("");
        let header = build_file_control_line(mode, declared_size, basename, enc)?;
        let cmd = build_scp_sink_command(&parent, enc)?;

        let mut file = tokio::fs::File::open(local_path)
            .await
            .map_err(|e| TransportError::Io(format!("Cannot open local file: {e}")))?;
        let mut ch = self.ssh_conn.open_session_channel().await?;
        ch.exec(true, cmd.as_bytes())
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;

        let mut ack_buf = Vec::new();
        let mut stderr = String::new();

        let res: Result<u64, TransportError> = async {
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            ch.data(&header[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;

            let mut buf = vec![0u8; SCP_UPLOAD_CHUNK_BYTES];
            let mut total = 0u64;
            loop {
                if cancel.is_cancelled() || self.session_cancel.is_cancelled() {
                    return Err(TransportError::Cancelled);
                }
                let n = file
                    .read(&mut buf)
                    .await
                    .map_err(|e| TransportError::Io(format!("Local file read failed: {e}")))?;
                if n == 0 {
                    break;
                }
                total = total.saturating_add(n as u64);
                if total > declared_size {
                    return Err(TransportError::Protocol(format!(
                        "Local file grew past declared SCP size ({total} > {declared_size})"
                    )));
                }
                ch.data(&buf[..n])
                    .await
                    .map_err(|e| TransportError::Io(e.to_string()))?;
            }
            if total != declared_size {
                return Err(TransportError::Protocol(format!(
                    "Local file ended early during SCP upload ({total} != {declared_size})"
                )));
            }
            ch.data(&build_ack()[..])
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            self.wait_for_ack(&mut ch, &mut ack_buf, &mut stderr, &cancel)
                .await?;
            Ok(total)
        }
        .await;

        let _ = ch.eof().await;
        let _ = ch.close().await;
        res
    }

    /// Download a remote file over `scp -f` to `local_path`, unlinking partial local output
    /// on error or cancellation (`scpBackend.cjs:645-692`, `11c1-109`).
    pub async fn download_file(
        &self,
        remote_path: &str,
        local_path: &Path,
        cancel: CancellationToken,
    ) -> Result<u64, TransportError> {
        if let Some(parent) = local_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
        }
        let mut file = tokio::fs::File::create(local_path)
            .await
            .map_err(|e| TransportError::Io(e.to_string()))?;
        let (tx, rx) = async_channel::bounded::<Bytes>(16);
        let reader = self.read_stream(remote_path, 0, tx, cancel.clone());
        let writer = async {
            let mut written = 0u64;
            while let Ok(chunk) = rx.recv().await {
                file.write_all(&chunk)
                    .await
                    .map_err(|e| TransportError::Io(e.to_string()))?;
                written = written.saturating_add(chunk.len() as u64);
            }
            file.flush()
                .await
                .map_err(|e| TransportError::Io(e.to_string()))?;
            Ok::<u64, TransportError>(written)
        };

        let result = tokio::try_join!(reader, writer);
        drop(file);
        match result {
            Ok((_read_n, written)) => Ok(written),
            Err(err) => {
                let _ = tokio::fs::remove_file(local_path).await;
                Err(err)
            }
        }
    }
}

