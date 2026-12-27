//! Authenticated hand-off from SSH to roaming terminal clients.
use crate::local_pty::LocalPtyTransport;
use crate::ssh::SshClientConnection;
use crate::traits::TerminalTransport;
use crate::types::*;
use bytes::Bytes;
use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub fn client_path(name: &str, configured: Option<&str>) -> String {
    if let Some(path) = configured.filter(|s| !s.is_empty()) {
        return path.into();
    }
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let family = if name == "mosh-client" { "mosh" } else { "et" };
    let platform = match std::env::consts::OS {
        "macos" => "darwin-universal".to_string(),
        "windows" => "win32-x64".into(),
        os => format!(
            "{os}-{}",
            if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x64"
            }
        ),
    };
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    for root in base
        .iter()
        .flat_map(|b| [b.join("../Resources"), b.join("resources")])
        .chain(
            cfg!(debug_assertions)
                .then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources")),
        )
    {
        let path = root.join(family).join(&platform).join(&exe);
        if path.is_file() {
            return path.to_string_lossy().into_owned();
        }
    }
    exe
}

pub(super) fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn parse_grant(output: &str) -> Result<(u16, String, Option<std::net::IpAddr>), TransportError> {
    let mut sniffer = crate::mosh_handshake::MoshConnectSniffer::new();
    if let Some(grant) = sniffer.feed(output) {
        let addr = grant.host.as_deref().and_then(|host| host.parse().ok());
        return Ok((grant.port, grant.key, addr));
    }
    let prompt = crate::mosh_handshake::classify_prompt(output);
    let detail = match prompt {
        crate::mosh_handshake::HandshakePrompt::Password => "the server asked for a password",
        crate::mosh_handshake::HandshakePrompt::Passphrase => "the server asked for a key passphrase",
        crate::mosh_handshake::HandshakePrompt::HostKey => "the server asked to confirm a host key",
        crate::mosh_handshake::HandshakePrompt::Mfa => "the server asked for a verification code",
        crate::mosh_handshake::HandshakePrompt::None => "mosh-server did not return a valid session grant",
    };
    Err(TransportError::Protocol(detail.into()))
}

#[derive(Default)]
struct MoshOptions {
    udp: Option<String>,
    prediction: Option<String>,
}

fn mosh_options(args: &[String]) -> Result<MoshOptions, TransportError> {
    let mut options = MoshOptions::default();
    let mut iter = args.iter();
    while let Some(word) = iter.next() {
        let (name, inline) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(a, b)| (a, Some(b)));
        let mut value = || {
            inline
                .or_else(|| iter.next().map(String::as_str))
                .ok_or_else(|| TransportError::Protocol(format!("missing value for {name}")))
        };
        match name {
            "--port" | "-p" => {
                let range = value()?;
                let (lo, hi) = range.split_once(':').unwrap_or((range, range));
                if !lo
                    .parse::<u16>()
                    .ok()
                    .zip(hi.parse::<u16>().ok())
                    .is_some_and(|(a, b)| a > 0 && a <= b)
                {
                    return Err(TransportError::Protocol(
                        "invalid Mosh UDP port range".into(),
                    ));
                }
                options.udp = Some(range.into());
            }
            "--predict" | "--prediction" => {
                let mode = value()?;
                if !matches!(mode, "adaptive" | "always" | "never" | "experimental") {
                    return Err(TransportError::Protocol(
                        "unknown Mosh prediction mode".into(),
                    ));
                }
                options.prediction = Some(mode.into());
            }
            "-a" => options.prediction = Some("always".into()),
            "-n" => options.prediction = Some("never".into()),
            _ => {
                return Err(TransportError::Unsupported(format!(
                    "unrecognized Mosh option: {name}"
                )));
            }
        }
    }
    Ok(options)
}

fn is_missing_mosh_server_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("command not found")
        || lower.contains("no such file or directory")
        || lower.contains("not found")
        || lower.contains("permission denied")
}

/// Interactive SSH shell/PTY fallback for bastions and PAM menus that reject or
/// interrupt non-interactive `exec_one_shot` (`TERM-04`). Feeds all bytes through
/// `MoshPtySwap` (redacting `MOSH IP` / `MOSH CONNECT` secrets from visible output)
/// and answers interactive prompts before swapping atomically to `mosh-client`.
async fn handshake_mosh_via_interactive_pty(
    cfg: &MoshConfig,
    conn: &SshClientConnection,
    command: &str,
    progress: &async_channel::Sender<TransportEvent>,
    handoff: &mut crate::mosh_handshake::MoshPtySwap,
    timeout: Duration,
) -> Result<(u16, String, Option<std::net::IpAddr>), TransportError> {
    let channel = conn.open_session_channel().await?;
    channel
        .request_pty(
            true,
            "xterm-256color",
            u32::from(cfg.cols.max(80)),
            u32::from(cfg.rows.max(24)),
            0,
            0,
            &[],
        )
        .await
        .map_err(|e| TransportError::Io(format!("Mosh handshake PTY request failed: {e}")))?;
    channel
        .request_shell(true)
        .await
        .map_err(|e| TransportError::Io(format!("Mosh handshake shell request failed: {e}")))?;

    let (mut ch_read, ch_write) = channel.split();
    let mut session = crate::mosh_handshake::HandshakeResponder::default();
    let saved_password = cfg.ssh.as_ref().and_then(|s| s.password.as_deref());
    let launch_line = format!("{command}\r");
    let mut command_sent = false;
    let mut collected = String::new();
    let deadline = tokio::time::Instant::now() + timeout;

    let result = loop {
        match tokio::time::timeout_at(deadline, ch_read.wait()).await {
            Err(_) => {
                break Err(TransportError::Timeout(
                    "waiting for Mosh interactive PTY handshake".into(),
                ));
            }
            Ok(Some(russh::ChannelMsg::Data { data }))
            | Ok(Some(russh::ChannelMsg::ExtendedData { data, .. })) => {
                let text = String::from_utf8_lossy(&data).into_owned();
                collected.push_str(&text);
                let visible = handoff.feed(&text);
                if !visible.is_empty() {
                    let _ = progress
                        .send(TransportEvent::Output(Bytes::from(visible)))
                        .await;
                }
                if handoff.phase() == "mosh-client" {
                    break parse_grant(&collected);
                }
                match session.push(&text, saved_password, None) {
                    crate::mosh_handshake::HandshakeReply::Answered(reply) => {
                        let _ = ch_write.data(reply.as_bytes()).await;
                    }
                    crate::mosh_handshake::HandshakeReply::NeedsUser(prompt_kind) => {
                        let prompt_label = match prompt_kind {
                            crate::mosh_handshake::HandshakePrompt::Password => {
                                "Password:".to_string()
                            }
                            crate::mosh_handshake::HandshakePrompt::Passphrase => {
                                "Passphrase:".to_string()
                            }
                            crate::mosh_handshake::HandshakePrompt::Mfa => {
                                "Verification code:".to_string()
                            }
                            crate::mosh_handshake::HandshakePrompt::HostKey => {
                                "Host key confirmation (yes/no):".to_string()
                            }
                            crate::mosh_handshake::HandshakePrompt::None => {
                                "Input:".to_string()
                            }
                        };
                        let (resp_tx, resp_rx) = async_channel::bounded(1);
                        let echo = matches!(
                            prompt_kind,
                            crate::mosh_handshake::HandshakePrompt::HostKey
                        );
                        if progress
                            .send(TransportEvent::Prompt(
                                crate::AuthPrompt::KeyboardInteractive {
                                    name: "Mosh Handshake".into(),
                                    instructions: String::new(),
                                    prompts: vec![(prompt_label, echo)],
                                    allow_login_password: false,
                                    totp_suggestion: None,
                                    respond: resp_tx,
                                },
                            ))
                            .await
                            .is_err()
                        {
                            break Err(TransportError::Cancelled);
                        }
                        let answer = match tokio::time::timeout_at(deadline, resp_rx.recv()).await {
                            Ok(Ok(Some(mut answers))) => {
                                answers.drain(..).next().unwrap_or_default()
                            }
                            _ => break Err(TransportError::Cancelled),
                        };
                        let line = format!("{answer}\r");
                        let _ = ch_write.data(line.as_bytes()).await;
                        // Clear buffered prompt text so the answered prompt does not
                        // re-trigger on the subsequent shell prompt.
                        session = crate::mosh_handshake::HandshakeResponder::default();
                    }
                    crate::mosh_handshake::HandshakeReply::Silent => {
                        if !command_sent {
                            command_sent = true;
                            let _ = ch_write.data(launch_line.as_bytes()).await;
                        }
                    }
                }
            }
            Ok(
                None
                | Some(russh::ChannelMsg::Eof)
                | Some(russh::ChannelMsg::Close)
                | Some(russh::ChannelMsg::ExitStatus { .. })
                | Some(russh::ChannelMsg::ExitSignal { .. }),
            ) => {
                if handoff.phase() == "mosh-client" {
                    break parse_grant(&collected);
                }
                break parse_grant(&collected);
            }
            Ok(Some(_)) => {}
        }
    };

    let _ = ch_write.eof().await;
    let _ = ch_write.close().await;
    result
}

pub async fn start_mosh(
    cfg: &MoshConfig,
    conn: &SshClientConnection,
    progress: &async_channel::Sender<TransportEvent>,
) -> Result<LocalPtyTransport, TransportError> {
    let options = mosh_options(&cfg.extra_args)?;
    let port_argument = options.udp.map(|v| format!(" -p {v}")).unwrap_or_default();
    let token = format!("NCTREADY{}", uuid::Uuid::new_v4().simple());
    // Mosh's renderer discards arbitrary OSCs. A printable challenge stays on the remote screen
    // until we acknowledge it over UDP. No shell history or interactive startup files are changed.
    let gate = format!(
        "parent=$$; (sleep 35; kill -TERM \"$parent\") </dev/null >/dev/null 2>&1 & guard=$!; printf '%s' {}; IFS= read -r nct_ack || exit 1; kill \"$guard\" 2>/dev/null; printf '\\r\\033[2K'; exec \"$SHELL\" -l",
        quote(&token)
    );
    let server = cfg
        .mosh_server_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or("mosh-server");
    let mut env = cfg.ssh.as_ref().map(|s| s.env.clone()).unwrap_or_default();
    let mut locales = env
        .iter()
        .filter(|(name, _)| {
            matches!(
                name.as_str(),
                "LANG"
                    | "LANGUAGE"
                    | "LC_ALL"
                    | "LC_CTYPE"
                    | "LC_NUMERIC"
                    | "LC_TIME"
                    | "LC_COLLATE"
                    | "LC_MONETARY"
                    | "LC_MESSAGES"
                    | "LC_PAPER"
                    | "LC_NAME"
                    | "LC_ADDRESS"
                    | "LC_TELEPHONE"
                    | "LC_MEASUREMENT"
                    | "LC_IDENTIFICATION"
            )
        })
        .map(|(name, value)| format!(" -l {}", quote(&format!("{name}={value}"))))
        .collect::<String>();
    if locales.is_empty() {
        locales.push_str(" -l LANG=C.UTF-8");
    }

    let command = format!(
        "if [ -n \"$SSH_CONNECTION\" ]; then set -- $SSH_CONNECTION; printf 'MOSH IP %s\\n' \"$3\"; fi; exec {} new -s -c 256{port_argument}{locales} -- sh -c {}",
        quote(server),
        quote(&gate)
    );
    let mut handoff = crate::mosh_handshake::MoshPtySwap::new(&cfg.session_id);
    let (port, key, ip) = match conn
        .exec_one_shot(&format!("sh -c {}", quote(&command)))
        .await
    {
        Ok(reply) if reply.exit_code == 0 => {
            if let Ok(grant) = parse_grant(&reply.stdout) {
                let _ = handoff.feed(&reply.stdout);
                grant
            } else {
                handshake_mosh_via_interactive_pty(
                    cfg,
                    conn,
                    &command,
                    progress,
                    &mut handoff,
                    Duration::from_secs(30),
                )
                .await?
            }
        }
        Ok(reply) if is_missing_mosh_server_error(&reply.stderr) => {
            // Never include the server grant (or a secret echoed by a wrapper) in diagnostics.
            let error = reply
                .stderr
                .lines()
                .filter(|s| !s.contains("MOSH CONNECT"))
                .take(4)
                .collect::<Vec<_>>()
                .join(" ");
            return Err(TransportError::Connect(format!(
                "mosh-server exited {}: {error}",
                reply.exit_code
            )));
        }
        Ok(_) | Err(_) => {
            handshake_mosh_via_interactive_pty(
                cfg,
                conn,
                &command,
                progress,
                &mut handoff,
                Duration::from_secs(30),
            )
            .await?
        }
    };
    emit(
        progress,
        &cfg.hostname,
        cfg.port,
        ConnectionStage::Forwarding,
        "SSH authenticated; waiting for the Mosh UDP session",
    )
    .await;
    let address = ip
        .map(|p| p.to_string())
        .unwrap_or_else(|| cfg.hostname.clone());
    if address != cfg.hostname {
        env.push(("MOSH_FALLBACK_HOST".into(), cfg.hostname.clone()));
    }
    if let Some(mode) = options.prediction {
        env.push(("MOSH_PREDICTION_DISPLAY".into(), mode));
    }
    env.extend([
        ("MOSH_KEY".into(), key.clone()),
        ("MOSH_NO_TERM_INIT".into(), "1".into()),
    ]);
    let client = client_path("mosh-client", cfg.mosh_binary.as_deref());
    let plan = handoff
        .finish(&client, Some(&cfg.hostname), &env)
        .unwrap_or_else(|| crate::mosh_handshake::MoshClientPlan {
            session_id: cfg.session_id.clone(),
            command: client,
            args: vec![address.clone(), port.to_string()],
            env: {
                let mut fallback = env.clone();
                fallback.push(("MOSH_KEY".into(), key.clone()));
                fallback
            },
        });
    let mut pty = LocalPtyTransport::spawn(LocalPtyConfig {
        session_id: plan.session_id,
        program: Some(plan.command),
        args: plan.args,
        env: plan.env,
        cols: cfg.cols.max(64),
        rows: cfg.rows,
        ..Default::default()
    })?;
    wait_for_remote(
        &mut pty,
        token.as_bytes(),
        "Mosh UDP",
        Duration::from_secs(25),
    )
    .await?;
    pty.write(Bytes::from_static(b"\n")).await?;
    pty.resize(cfg.cols, cfg.rows).await?;
    Ok(pty)
}

pub(crate) async fn emit(
    tx: &async_channel::Sender<TransportEvent>,
    host: &str,
    port: u16,
    stage: ConnectionStage,
    message: &str,
) {
    let mut progress = ConnectionProgressEvent::new(
        1,
        1,
        host,
        format!("{host}:{port}"),
        stage,
        Some(message.to_string()),
    );
    progress.log_line = format!("{host} - {message}");
    let _ = tx.send(TransportEvent::ConnectionProgress(progress)).await;
}

pub(crate) async fn wait_for_remote(
    pty: &mut LocalPtyTransport,
    token: &[u8],
    protocol: &str,
    timeout: Duration,
) -> Result<(), TransportError> {
    let events = pty.events();
    let mut pending = Vec::new();
    let result = tokio::time::timeout(timeout, async {
        while let Ok(event) = events.recv().await {
            match event {
                TransportEvent::Output(bytes) => {
                    pending.extend_from_slice(&bytes);
                    if let Some(i) = pending.windows(token.len()).position(|s| s == token) {
                        pty.prepend_output(pending.split_off(i + token.len()));
                        return Ok(());
                    }
                    if pending.len() > 32768 {
                        pending.drain(..pending.len() - 16384);
                    }
                }
                TransportEvent::Error(e) => return Err(TransportError::Connect(e)),
                TransportEvent::Exited(code) => {
                    let code = code.code();
                    let text = String::from_utf8_lossy(&pending);
                    let diagnostic = text
                        .lines()
                        .filter(|l| {
                            !l.trim().is_empty()
                                && !l.contains("MOSH CONNECT")
                                && !l.contains("passkey")
                                && !l.contains("NCTREADY")
                        })
                        .last()
                        .unwrap_or("")
                        .trim();
                    return Err(TransportError::Connect(format!(
                        "{protocol} exited {code:?} before remote shell was ready: {diagnostic}"
                    )));
                }
                _ => {}
            }
        }
        Err(TransportError::Cancelled)
    })
    .await
    .map_err(|_| TransportError::Timeout(format!("waiting for the remote {protocol} shell")))?;
    result
}

pub(super) struct BootstrapFiles<'a> {
    pub(super) dir: &'a Path,
    pending: Vec<(String, std::fs::File, String)>,
}

impl BootstrapFiles<'_> {
    pub(super) fn stage(&mut self, name: &str, content: &str, executable: bool) -> Result<PathBuf, TransportError> {
        let path = self.dir.join(name);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if executable { 0o700 } else { 0o600 });
        }
        self.pending.push((name.to_owned(), options.open(&path)?, content.to_owned()));
        Ok(path)
    }
}

#[cfg(unix)]
mod et_lease;

#[cfg(unix)]
pub fn reap_inactive_et_sessions() {
    let root = crate::local_pty::netcatty_temp_dir();
    if crate::local_pty::assert_safe_temp_dir(&root, None).is_ok() {
        et_lease::reap(&root);
    }
}

pub(crate) struct EtCredentials {
    _directory: tempfile::TempDir,
    #[cfg(unix)]
    _lease: Option<std::fs::File>,
}

pub async fn start_et(
    cfg: &EtConfig,
    ssh: &SshConnectConfig,
    conn: &SshClientConnection,
    events: &async_channel::Sender<TransportEvent>,
) -> Result<(LocalPtyTransport, tempfile::TempDir), TransportError> {
    start_et_with_timeout(cfg, ssh, conn, events, Duration::from_secs(30)).await
}

#[doc(hidden)]
pub async fn start_et_with_timeout(
    cfg: &EtConfig,
    ssh: &SshConnectConfig,
    conn: &SshClientConnection,
    events: &async_channel::Sender<TransportEvent>,
    timeout: Duration,
) -> Result<(LocalPtyTransport, tempfile::TempDir), TransportError> {
    let (pty, credentials) = launch_et_with_timeout(cfg, ssh, conn, events, false, timeout).await?;
    Ok((pty, credentials._directory))
}

pub(crate) async fn start_managed_et(
    cfg: &EtConfig,
    ssh: &SshConnectConfig,
    conn: &SshClientConnection,
    events: &async_channel::Sender<TransportEvent>,
) -> Result<(LocalPtyTransport, EtCredentials), TransportError> {
    launch_et_with_timeout(cfg, ssh, conn, events, true, Duration::from_secs(30)).await
}

async fn launch_et_with_timeout(
    cfg: &EtConfig,
    ssh: &SshConnectConfig,
    conn: &SshClientConnection,
    events: &async_channel::Sender<TransportEvent>,
    managed: bool,
    timeout: Duration,
) -> Result<(LocalPtyTransport, EtCredentials), TransportError> {
    let root = crate::local_pty::netcatty_temp_dir();
    std::fs::create_dir_all(&root)?;
    crate::local_pty::assert_safe_temp_dir(&root, None)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix("et-");
    #[cfg(unix)]
    if managed {
        builder.prefix(et_lease::PREFIX);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let private = builder.tempdir_in(root)?;
    let mut args = vec![
        "--logdir".into(),
        private.path().display().to_string(),
        "--port".into(),
        cfg.et_port.to_string(),
    ];
    let mut env = vec![("ET_NO_TELEMETRY".into(), "1".into())];
    let mut files = BootstrapFiles { dir: private.path(), pending: Vec::new() };
    crate::et_ssh::prepare(&mut files, cfg, ssh, conn, &mut args, &mut env).await?;
    // A kill before registration may leave empty placeholders, never credential bytes.
    #[cfg(unix)]
    let lease = managed.then(|| et_lease::claim(&files)).transpose()?;
    for (_, mut file, content) in files.pending {
        std::io::Write::write_all(&mut file, content.as_bytes())?;
    }
    let credentials = EtCredentials {
        #[cfg(unix)]
        _lease: lease,
        _directory: private,
    };
    args.extend(cfg.extra_args.iter().cloned());
    args.push(format!("{}@{}", ssh.username, cfg.hostname));
    emit(
        events,
        &cfg.hostname,
        cfg.et_port,
        ConnectionStage::Forwarding,
        "SSH authenticated; waiting for the Eternal Terminal session",
    )
    .await;
    let mut pty = LocalPtyTransport::spawn(LocalPtyConfig {
        session_id: cfg.session_id.clone(),
        program: Some(client_path("et", cfg.et_binary.as_deref())),
        args,
        env,
        cols: cfg.cols,
        rows: cfg.rows,
        ..Default::default()
    })?;
    wait_for_et_with_timeout(&mut pty, credentials._directory.path(), timeout).await?;
    Ok((pty, credentials))
}

// The packaged ET 6.2 client only reports its first window size after it has authenticated
// its encrypted INITIAL_RESPONSE and entered the terminal loop (TerminalClient.cpp).
// Its process-scoped diagnostic file allows the PTY and the user's login shell to remain untouched.
fn et_terminal_ready(dir: &Path) -> std::io::Result<bool> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("etclient-")
            || name.starts_with("etclient-stderr")
            || !name.ends_with(".log")
        {
            continue;
        }
        let mut file = std::fs::File::open(entry.path())?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(16384)))?;
        let mut bytes = Vec::new();
        file.take(16384).read_to_end(&mut bytes)?;
        if String::from_utf8_lossy(&bytes).lines().any(|line| {
            line.contains(" TerminalClient.cpp:") && line.contains("] Window size changed: row: ")
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn et_failure(dir: &Path, initial: &[u8]) -> &'static str {
    let mut data = initial.to_vec();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for path in entries.flatten().map(|e| e.path()).filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("etclient-stderr-"))
        }) {
            if let Ok(file) = std::fs::File::open(path) {
                let _ = file.take(32768).read_to_end(&mut data);
            }
        }
    }
    let diagnostic = String::from_utf8_lossy(&data).to_ascii_lowercase();
    for (pattern, message) in [
        ("host key verification", "OpenSSH rejected the ET host key"),
        ("permission denied", "OpenSSH rejected the ET credentials"),
        (
            "bad configuration option",
            "OpenSSH rejected the session configuration",
        ),
        (
            "cannot open user config",
            "OpenSSH could not read the session configuration",
        ),
        (
            "connection refused",
            "the ET or SSH port refused the connection",
        ),
        ("connection timed out", "the ET connection timed out"),
        (
            "etterminal:",
            "the remote etterminal program could not start",
        ),
        (
            "error starting et process",
            "the remote ET bootstrap failed",
        ),
        (
            "could not make initial connection",
            "the ET server handshake failed",
        ),
    ] {
        if diagnostic.contains(pattern) {
            return message;
        }
    }
    "ET stopped before the remote terminal opened"
}

async fn wait_for_et_with_timeout(
    pty: &mut LocalPtyTransport,
    dir: &Path,
    timeout: Duration,
) -> Result<(), TransportError> {
    let events = pty.events();
    let mut initial = Vec::new();
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut ticks = tokio::time::interval(Duration::from_millis(50));
    loop {
        tokio::select! {
            _=&mut deadline=>return Err(TransportError::Timeout("waiting for the encrypted ET session".into())),
            _ = ticks.tick() => {
                // ET 7.1.1 switches its private PTY to raw mode after INITIAL_RESPONSE.
                // Its window-size log is verbose-only; never enable it to infer readiness.
                #[cfg(unix)]
                if pty.console_is_raw() {
                    pty.prepend_output(initial);
                    return Ok(());
                }
                if et_terminal_ready(dir)? {
                    pty.prepend_output(initial);
                    return Ok(());
                }
            },
            event=events.recv()=>match event.map_err(|_|TransportError::Cancelled)?{
                TransportEvent::Output(b)=>{initial.extend_from_slice(&b);if initial.len()>65536{initial.drain(..initial.len()-65536);}},
                TransportEvent::Error(message)=>return Err(TransportError::Connect(message)),
                TransportEvent::Exited(exit)=>return Err(TransportError::Connect(format!("{} (exit {:?})",et_failure(dir,&initial),exit.code()))),
                _=>{}
            }
        }
    }
}

#[cfg(test)]
#[path = "roaming_tests.rs"]
mod tests;
