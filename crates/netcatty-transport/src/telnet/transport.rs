use super::*;

/// Telnet / Serial auto-login detector matching `electron/bridges/telnetAutoLogin.cjs`.
#[derive(Clone, Debug)]
pub struct TelnetAutoLogin {
    pub(super) username: String,
    pub(super) password: Option<String>,
    pub(super) sent_wake: bool,
    pub(super) sent_username: bool,
    pub(super) sent_password: bool,
    pub(super) disabled: bool,
    pub(super) completed: bool,
    pub(super) expired: bool,
    pub(super) user_input_notified: bool,
    pub(super) incomplete_notified: bool,
    pub(super) tail: String,
    pub(super) startup: tokio::sync::watch::Sender<LoginStartup>,
    pub(super) started_at: Instant,
    pub(super) timeout: Duration,
}

impl TelnetAutoLogin {
    pub fn new(username: Option<String>, password: Option<String>) -> Self {
        Self::with_timeout(
            username,
            password,
            Duration::from_millis(AUTO_LOGIN_DEFAULT_TIMEOUT_MS),
        )
    }

    pub fn with_timeout(
        username: Option<String>,
        password: Option<String>,
        timeout: Duration,
    ) -> Self {
        let user = username.map(|u| u.trim().to_string()).unwrap_or_default();
        let has_creds = !user.is_empty() || password.is_some();
        Self {
            username: user,
            password,
            sent_wake: false,
            sent_username: false,
            sent_password: false,
            disabled: !has_creds,
            completed: false,
            expired: false,
            user_input_notified: false,
            incomplete_notified: false,
            tail: String::new(),
            startup: tokio::sync::watch::channel(LoginStartup::Waiting).0,
            started_at: Instant::now(),
            timeout,
        }
    }

    pub(crate) fn startup(&self) -> Option<tokio::sync::watch::Receiver<LoginStartup>> {
        self.has_credentials().then(|| self.startup.subscribe())
    }

    pub(super) fn has_credentials(&self) -> bool {
        !self.username.is_empty() || self.password.is_some()
    }

    pub(super) fn set_startup(&self, next: LoginStartup) {
        self.startup.send_if_modified(|current| {
            if *current == next || *current == LoginStartup::Cancelled {
                return false;
            }
            *current = next;
            true
        });
    }

    pub(crate) fn serial_tick(&mut self) {
        if !self.completed && !self.disabled && self.is_expired() {
            self.disabled = true;
            let at_prompt = is_username_prompt(&self.tail) || is_telnet_password_prompt(&self.tail);
            if self.has_sent_credentials() && at_prompt {
                self.incomplete_notified = true;
            }
        }
        if self.incomplete_notified {
            self.set_startup(LoginStartup::Cancelled);
        }
    }

    pub(crate) fn expire_on_timer(&mut self) {
        self.expired = true;
        self.serial_tick();
    }

    pub(super) fn append_tail(&mut self, text: &str) {
        self.tail.push_str(text);
        if self.tail.chars().count() > AUTO_LOGIN_TAIL_CHAR_LIMIT {
            self.tail = safe_unicode_tail(&self.tail, AUTO_LOGIN_TAIL_CHAR_LIMIT).to_string();
        }
    }

    pub(super) fn has_sent_credentials(&self) -> bool {
        self.sent_password || self.sent_username
    }

    pub(super) fn is_expired(&self) -> bool {
        self.expired || self.started_at.elapsed() > self.timeout
    }

    pub(crate) fn expiry_deadline(&self) -> Option<tokio::time::Instant> {
        (!self.disabled && !self.completed && self.has_credentials())
            .then(|| tokio::time::Instant::from_std(self.started_at + self.timeout + Duration::from_millis(1)))
    }

    pub(super) fn complete_if_ready(&mut self) {
        if self.has_sent_credentials() && is_command_prompt(&self.tail) {
            self.disabled = true;
            self.completed = true;
            self.set_startup(LoginStartup::Ready);
        }
    }

    pub(crate) fn has_unsent_credentials(&self) -> bool {
        !self.disabled && ((!self.sent_username && !self.username.is_empty())
            || (!self.sent_password && self.password.is_some()))
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn is_completed(&self) -> bool {
        self.completed
    }

    pub fn is_incomplete(&self) -> bool {
        self.incomplete_notified
    }

    /// Processes incoming terminal output and returns any automatic responses
    /// to write to the remote peer.
    pub fn feed(&mut self, text_bytes: &[u8]) -> Option<Vec<u8>> {
        self.feed_text(&String::from_utf8_lossy(text_bytes))
            .map(|reply| normalize_nvt_newlines(&reply).into_bytes())
    }

    pub(crate) fn feed_serial(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let reply = self.feed_text(&String::from_utf8_lossy(bytes));
        self.serial_tick();
        reply.map(String::into_bytes)
    }

    pub(super) fn feed_text(&mut self, text: &str) -> Option<String> {
        if self.is_expired() {
            self.disabled = true;
            self.append_tail(text);
            if is_username_prompt(&self.tail) || is_telnet_password_prompt(&self.tail) {
                if !self.completed {
                    self.incomplete_notified = true;
                    self.set_startup(LoginStartup::Cancelled);
                }
            }
            return None;
        }
        if self.disabled {
            return None;
        }

        self.append_tail(text);
        self.complete_if_ready();
        if self.disabled {
            return None;
        }

        if !self.sent_wake && is_continue_prompt(&self.tail) {
            self.sent_wake = true;
            return Some("\r".into());
        }

        let mut replies = String::new();
        if !self.sent_username
            && (!self.username.is_empty() || self.password.is_some())
            && (is_username_prompt(&self.tail) || has_username_prompt_before_password(&self.tail))
        {
            self.sent_username = true;
            replies.push_str(&self.username);
            replies.push('\r');
            self.complete_if_ready();
        }

        if !self.disabled && !self.sent_password {
            if let Some(ref pass) = self.password {
                if is_telnet_password_prompt(&self.tail) {
                    self.sent_password = true;
                    replies.push_str(pass);
                    replies.push('\r');
                    self.complete_if_ready();
                }
            } else if !self.completed && is_telnet_password_prompt(&self.tail) {
                self.incomplete_notified = true;
            }
        }

        if replies.is_empty() {
            None
        } else {
            Some(replies)
        }
    }

    /// Handles user keyboard input (`11b4-062`).
    /// Bare CR/LF wake input before any prompt or sent credentials leaves auto-login
    /// armed and returns `false`. Any other input (or input after prompt/disable)
    /// disables auto-login and returns `true` once.
    pub fn handle_user_input(&mut self, data: &str) -> bool {
        self.handle_input_bytes(data.as_bytes())
    }

    pub(crate) fn handle_input_bytes(&mut self, data: &[u8]) -> bool {
        let wake_only = !data.is_empty() && data.iter().all(|b| matches!(b, b'\r' | b'\n'));
        if wake_only
            && !self.is_expired()
            && !self.disabled
            && !self.sent_username
            && !self.sent_password
            && !is_username_prompt(&self.tail)
            && !is_telnet_password_prompt(&self.tail)
        {
            return false;
        }
        self.disabled = true;
        if self.user_input_notified {
            return false;
        }
        self.user_input_notified = true;
        self.set_startup(LoginStartup::Cancelled);
        true
    }

    pub fn cancel(&mut self) {
        self.disabled = true;
    }
}

/// One device's decoded login prompts and its matching reply encoding.
pub(crate) struct EncodedAutoLogin {
    pub(crate) detector: TelnetAutoLogin,
    decoder: TerminalOutputDecoder,
}

impl EncodedAutoLogin {
    pub(crate) fn new(username: Option<String>, password: Option<String>, charset: Option<&str>) -> Self {
        Self::with_timeout(
            username,
            password,
            charset,
            Duration::from_millis(AUTO_LOGIN_DEFAULT_TIMEOUT_MS),
        )
    }

    pub(crate) fn with_timeout(
        username: Option<String>,
        password: Option<String>,
        charset: Option<&str>,
        timeout: Duration,
    ) -> Self {
        Self {
            detector: TelnetAutoLogin::with_timeout(username, password, timeout),
            decoder: TerminalOutputDecoder::new(charset.unwrap_or("utf-8")),
        }
    }

    pub(crate) fn set_encoding(&mut self, charset: &str) {
        self.decoder.set_encoding(charset);
    }

    pub(super) fn response(&mut self, bytes: &[u8]) -> Option<String> {
        if !self.detector.has_credentials() {
            return None;
        }
        let text = self.decoder.decode_chunk(bytes);
        if text.is_empty() {
            return None;
        }
        self.detector.feed_text(&text)
    }

    pub(super) fn feed_telnet(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let reply = self.response(bytes)?;
        Some(encode_terminal_input(&normalize_nvt_newlines(&reply), self.decoder.encoding()))
    }

    pub(crate) fn feed_serial(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let reply = self.response(bytes);
        self.detector.serial_tick();
        reply.map(|reply| encode_terminal_input(&reply, self.decoder.encoding()))
    }
}

pub(super) enum TelnetCmd {
    Write(Vec<u8>),
    Transfer(Vec<u8>, oneshot::Sender<std::io::Result<()>>),
    Resize(u16, u16),
}

/// Real async RFC 854 Telnet transport over `tokio::net::TcpStream`.
pub struct TelnetTransport {
    pub(super) session_id: String,
    pub(super) events_rx: async_channel::Receiver<TransportEvent>,
    pub(super) cmd_tx: mpsc::Sender<TelnetCmd>,
    pub(super) urgent_tx: mpsc::UnboundedSender<Vec<u8>>,
    pub(super) protocol: Arc<Mutex<TelnetProtocol>>,
    pub(super) protocol_active: Arc<AtomicBool>,
    pub(super) auto_login: Arc<Mutex<EncodedAutoLogin>>,
    pub(super) file_transfer: Arc<AtomicBool>,
    pub(super) line_delay_ms: u64,
    pub(super) cancel: CancellationToken,
    pub(super) paste_interrupt: tokio::sync::watch::Sender<u64>,
}

pub(super) fn readable_output(
    bytes: Bytes,
    auto_login: &Mutex<EncodedAutoLogin>,
    writer: &mpsc::UnboundedSender<Vec<u8>>,
    protocol_active: &AtomicBool,
    protocol: &Mutex<TelnetProtocol>,
) -> Bytes {
    let active = protocol_active.load(Ordering::Acquire);
    let normalized = if active {
        protocol.lock().normalize_display(&bytes)
    } else {
        bytes.to_vec()
    };
    if !normalized.is_empty() {
        if let Some(reply) = auto_login.lock().feed_telnet(&normalized) {
            let wire = if active {
                encode_telnet_tx(&reply)
            } else {
                reply
            };
            let _ = writer.send(wire);
        }
    }
    Bytes::from(normalized)
}

impl TelnetTransport {
    pub async fn connect(config: TelnetConfig) -> Result<Self, TransportError> {
        Self::connect_inner(config, false, Duration::from_millis(AUTO_LOGIN_DEFAULT_TIMEOUT_MS))
            .await
    }

    pub async fn connect_with_raw_output(config: TelnetConfig) -> Result<Self, TransportError> {
        Self::connect_inner(config, true, Duration::from_millis(AUTO_LOGIN_DEFAULT_TIMEOUT_MS))
            .await
    }

    #[cfg(test)]
    pub(super) async fn connect_with_auto_login_timeout(
        config: TelnetConfig,
        raw_output: bool,
        auto_login_timeout: Duration,
    ) -> Result<Self, TransportError> {
        Self::connect_inner(config, raw_output, auto_login_timeout).await
    }

    pub(super) async fn connect_inner(
        config: TelnetConfig,
        raw_output: bool,
        auto_login_timeout: Duration,
    ) -> Result<Self, TransportError> {
        let addr = format!("{}:{}", config.hostname, config.port);
        let timeout = Duration::from_secs(config.connect_timeout_secs.max(1));
        let stream: crate::ssh::BoxedStream = if let Some(vpn) = config.openvpn.as_ref() {
            Box::new(crate::openvpn::connect(vpn, &config.hostname, config.port, timeout).await?)
        } else {
            let stream = tokio::time::timeout(timeout, TcpStream::connect(&addr))
                .await
                .map_err(|_| TransportError::Timeout(format!("Telnet connect timed out to {addr}")))?
                .map_err(|e| TransportError::Connect(format!("Telnet connect failed to {addr}: {e}")))?;
            let _ = stream.set_nodelay(true);
            Box::new(stream)
        };
        let (mut reader, mut writer) = tokio::io::split(stream);

        let (events_tx, events_rx) = async_channel::bounded(512);
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<TelnetCmd>(256);
        let (urgent_tx, mut urgent_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let cancel = CancellationToken::new();
        let file_transfer = Arc::new(AtomicBool::new(false));
        // Lazy Telnet protocol activation (`telnetSession.cjs:64, 170-177`):
        // stays inactive until RX observes a 0xFF IAC byte so raw-TCP-on-23 peers
        // never receive unsolicited IAC/NAWS/TTYPE commands.
        let protocol_active = Arc::new(AtomicBool::new(false));

        let protocol = Arc::new(Mutex::new(TelnetProtocol::new(
            config.term.clone(),
            config.cols,
            config.rows,
        )));
        let auto_login = Arc::new(Mutex::new(EncodedAutoLogin::with_timeout(
            config.username.clone(),
            config.password.clone(),
            config.terminal_charset.as_deref(),
            auto_login_timeout,
        )));

        let _ = events_tx.try_send(TransportEvent::Status(SessionStatus::Connected));

        // Writer loop with debounced NAWS and priority urgent writes.
        let proto_w = Arc::clone(&protocol);
        let active_w = Arc::clone(&protocol_active);
        let debounce_ms = config.naws_debounce_ms;
        let write_loop = async move {
            let mut pending_resize: Option<(u16, u16)> = None;
            loop {
                tokio::select! {
                    biased;
                    Some(urgent) = urgent_rx.recv() => {
                        if writer.write_all(&urgent).await.is_err() || writer.flush().await.is_err() {
                            break;
                        }
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            TelnetCmd::Write(bytes) => {
                                if writer.write_all(&bytes).await.is_err() || writer.flush().await.is_err() {
                                    break;
                                }
                            }
                            TelnetCmd::Transfer(bytes, completed) => {
                                let written = async {
                                    writer.write_all(&bytes).await?;
                                    writer.flush().await
                                }.await;
                                let failed = written.is_err();
                                let _ = completed.send(written);
                                if failed { break; }
                            }
                            TelnetCmd::Resize(c, r) => {
                                pending_resize = Some((c, r));
                                {
                                    let mut p = proto_w.lock();
                                    p.cols = c;
                                    p.rows = r;
                                }
                                if debounce_ms == 0 {
                                    if let Some((cols, rows)) = pending_resize.take() {
                                        let enabled = active_w.load(Ordering::Acquire)
                                            && proto_w.lock().naws_enabled;
                                        if enabled {
                                            let frame = encode_naws(cols, rows);
                                            if writer.write_all(&frame).await.is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ = tokio::time::sleep(Duration::from_millis(debounce_ms.max(1))), if pending_resize.is_some() => {
                        if let Some((cols, rows)) = pending_resize.take() {
                            let enabled = {
                                let mut p = proto_w.lock();
                                p.cols = cols;
                                p.rows = rows;
                                active_w.load(Ordering::Acquire) && p.naws_enabled
                            };
                            if enabled {
                                let frame = encode_naws(cols, rows);
                                if writer.write_all(&frame).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        };

        // Reader loop handling lazy IAC activation, ECHO events, and silent auto-login expiry.
        let proto_r = Arc::clone(&protocol);
        let active_r = Arc::clone(&protocol_active);
        let events_tx_r = events_tx.clone();
        let urgent_tx_r = urgent_tx.clone();
        let auto_login_r = Arc::clone(&auto_login);
        let login_on_exit = Arc::clone(&auto_login);
        let transfer_r = Arc::clone(&file_transfer);
        let read_loop = async move {
            let mut buf = [0u8; 8192];
            loop {
                let expiry = auto_login_r.lock().detector.expiry_deadline();
                tokio::select! {
                    _ = async {
                        if let Some(deadline) = expiry {
                            tokio::time::sleep_until(deadline).await;
                        }
                    }, if expiry.is_some() => {
                        auto_login_r.lock().detector.expire_on_timer();
                    }
                    res = reader.read(&mut buf) => {
                        match res {
                            Ok(0) => break,
                            Ok(n) => {
                                let chunk = &buf[..n];
                                let (clean, iac_reply, echo_events) =
                                    if !active_r.load(Ordering::Acquire) {
                                        if !chunk.contains(&IAC) {
                                            (chunk.to_vec(), Vec::new(), Vec::new())
                                        } else {
                                            active_r.store(true, Ordering::Release);
                                            let mut proto = proto_r.lock();
                                            let mut reply = proto.start_negotiation();
                                            let (clean, rx_reply) = proto.process_rx(chunk);
                                            reply.extend_from_slice(&rx_reply);
                                            let echo = proto.take_echo_events();
                                            (clean, reply, echo)
                                        }
                                    } else {
                                        let mut proto = proto_r.lock();
                                        let (clean, reply) = proto.process_rx(chunk);
                                        let echo = proto.take_echo_events();
                                        (clean, reply, echo)
                                    };
                                if !iac_reply.is_empty() {
                                    let _ = urgent_tx_r.send(iac_reply);
                                }
                                let mut send_closed = false;
                                for (remote_echo, local_echo) in echo_events {
                                    if events_tx_r
                                        .send(TransportEvent::TelnetEchoMode {
                                            remote_echo,
                                            local_echo,
                                        })
                                        .await
                                        .is_err()
                                    {
                                        send_closed = true;
                                        break;
                                    }
                                }
                                if send_closed {
                                    break;
                                }
                                if clean.is_empty() { continue; }
                                let bytes = Bytes::from(clean);
                                let event = if raw_output || transfer_r.load(Ordering::Acquire) {
                                    TransportEvent::FileTransferOutput(bytes)
                                } else {
                                    let text = readable_output(
                                        bytes,
                                        &auto_login_r,
                                        &urgent_tx_r,
                                        &active_r,
                                        &proto_r,
                                    );
                                    if text.is_empty() { continue; }
                                    TransportEvent::Output(text)
                                };
                                if events_tx_r.send(event).await.is_err() {
                                    break;
                                }
                            }
                            Err(err) => return Err(err.to_string()),
                        }
                    }
                }
            }
            Ok(())
        };

        let stop = cancel.clone();
        tokio::spawn(async move {
            // Own both halves in one task. Leaving select drops both receivers and
            // any pending socket write or transfer receipt before publishing exit.
            let result = tokio::select! {
                biased;
                _ = stop.cancelled() => Ok(()),
                result = async {
                    // Share the task budget fairly even under continuous output.
                    tokio::select! {
                        result = read_loop => result,
                        _ = write_loop => Err("Telnet writer closed".into()),
                    }
                } => result,
            };
            stop.cancel();
            login_on_exit.lock().detector.set_startup(LoginStartup::Cancelled);
            let exit_code = i32::from(result.is_err());
            if let Err(message) = result {
                let _ = events_tx.send(TransportEvent::Error(message)).await;
            }
            let _ = events_tx.send(TransportEvent::Exited(netcatty_domain::session_exit::SessionExit::Exited(Some(exit_code)))).await;
            let _ = events_tx
                .send(TransportEvent::Status(SessionStatus::Disconnected))
                .await;
        });

        Ok(Self {
            session_id: config.session_id,
            events_rx,
            cmd_tx,
            urgent_tx,
            protocol,
            protocol_active,
            auto_login,
            file_transfer,
            line_delay_ms: config.line_delay_ms,
            cancel,
            paste_interrupt: tokio::sync::watch::channel(0).0,
        })
    }

    pub fn is_server_echo(&self) -> bool {
        self.protocol.lock().server_echo
    }

    pub fn is_protocol_active(&self) -> bool {
        self.protocol_active.load(Ordering::Acquire)
    }

    pub fn echo_mode(&self) -> (bool, bool) {
        let p = self.protocol.lock();
        (p.server_echo, p.local_echo)
    }
}

#[async_trait]
impl TerminalTransport for TelnetTransport {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.events_rx.clone()
    }

    fn set_file_transfer_active(&self, active: bool) {
        self.file_transfer.store(active, Ordering::Release);
    }

    fn file_transfer_display_output(&self, bytes: Bytes) -> Bytes {
        readable_output(bytes, &self.auto_login, &self.urgent_tx, &self.protocol_active, &self.protocol)
    }

    async fn write_file_transfer(&self, data: Bytes) -> Result<(), TransportError> {
        if self.cancel.is_cancelled() {
            return Err(TransportError::Io("Telnet session closed".into()));
        }
        // Escape 0xFF as IAC IAC for Telnet ZMODEM peers (`telnetSession.cjs:303-321`).
        let (completed, written) = oneshot::channel();
        self.cmd_tx.send(TelnetCmd::Transfer(encode_telnet_tx(&data), completed)).await
            .map_err(|_| TransportError::Io("Telnet writer closed".into()))?;
        written.await.map_err(|_| TransportError::Io("Telnet writer closed".into()))??;
        Ok(())
    }

    fn login_startup(&self) -> Option<tokio::sync::watch::Receiver<LoginStartup>> {
        self.auto_login.lock().detector.startup()
    }

    fn set_text_encoding(&self, charset: &str) {
        self.auto_login.lock().set_encoding(charset);
    }

    fn notify_user_input(&self, data: &[u8]) {
        self.auto_login.lock().detector.handle_input_bytes(data);
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        self.notify_user_input(&data);
        self.write_classified(data).await
    }

    async fn write_classified(&self, data: Bytes) -> Result<(), TransportError> {
        if self.cancel.is_cancelled() {
            return Err(TransportError::Io("Telnet session closed".into()));
        }
        let normalized_bytes = normalize_nvt_newlines_bytes(&data);
        let active = self.protocol_active.load(Ordering::Acquire);
        if self.line_delay_ms > 0 && normalized_bytes.contains(&b'\n') {
            let mut interrupt_rx = self.paste_interrupt.subscribe();
            let _ = interrupt_rx.borrow_and_update();
            for line in normalized_bytes.split_inclusive(|&b| b == b'\n') {
                if self.cancel.is_cancelled() {
                    return Err(TransportError::Io("Telnet session closed".into()));
                }
                if interrupt_rx.has_changed().unwrap_or(false) {
                    return Ok(());
                }
                let encoded = if active {
                    encode_telnet_tx(line)
                } else {
                    line.to_vec()
                };
                self.cmd_tx
                    .send(TelnetCmd::Write(encoded))
                    .await
                    .map_err(|_| TransportError::Io("Telnet writer closed".into()))?;
                tokio::select! {
                    biased;
                    _ = self.cancel.cancelled() => return Err(TransportError::Io("Telnet session closed".into())),
                    _ = interrupt_rx.changed() => return Ok(()),
                    _ = tokio::time::sleep(Duration::from_millis(self.line_delay_ms)) => {}
                }
            }
            return Ok(());
        }

        let encoded = if active {
            encode_telnet_tx(&normalized_bytes)
        } else {
            normalized_bytes
        };
        self.cmd_tx
            .send(TelnetCmd::Write(encoded))
            .await
            .map_err(|_| TransportError::Io("Telnet writer closed".into()))
    }

    async fn resize(&self, cols: u16, rows: u16) -> Result<(), TransportError> {
        self.cmd_tx
            .send(TelnetCmd::Resize(cols, rows))
            .await
            .map_err(|_| TransportError::Io("Telnet writer closed".into()))
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.paste_interrupt.send_modify(|gen| *gen = gen.wrapping_add(1));
        let payload = if self.protocol_active.load(Ordering::Acquire) {
            vec![IAC, IP, 0x03]
        } else {
            vec![0x03]
        };
        self.urgent_tx
            .send(payload)
            .map_err(|_| TransportError::Io("Telnet writer closed".into()))
    }

    async fn exec_one_shot(&self, _command: &str) -> Result<ExecOutput, TransportError> {
        Err(TransportError::Unsupported(
            "exec_one_shot is not supported on Telnet transports".into(),
        ))
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.cancel.cancel();
        self.cmd_tx.closed().await;
        self.urgent_tx.closed().await;
        Ok(())
    }
}

impl Drop for TelnetTransport {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
