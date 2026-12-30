//! Serial port enumeration, `serialport 4.10` transport, CJK byte-oriented backspace,
//! wake-resilient auto-login, and YMODEM file transfer state machine.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use parking_lot::Mutex;
use serialport::{DataBits, FlowControl, Parity, SerialPort, SerialPortType, StopBits};

use crate::telnet::{EncodedAutoLogin, TelnetAutoLogin};
use crate::traits::{LoginStartup, TerminalTransport};
use crate::types::{
    ExecOutput, SerialConfig, SerialFlowControl, SerialParity, SerialPortInfo, SerialStopBits,
    SessionStatus, TransportError, TransportEvent,
};

#[cfg(any(windows, test))]
mod pipe;
#[cfg(windows)]
mod windows_port;

/// Rich serial port descriptor for `SerialConnectModal` (includes USB VID/PID & friendly label).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortSummary {
    pub port_name: String,
    pub friendly_label: String,
    pub port_type: String,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
}

/// Enumerate available serial ports with structured friendly labels and USB VID/PID metadata.
pub fn list_serial_port_infos() -> Result<Vec<SerialPortSummary>, TransportError> {
    let ports = serialport::available_ports()
        .map_err(|e| TransportError::Io(format!("failed to enumerate serial ports: {e}")))?;

    Ok(ports
        .into_iter()
        .map(|p| match p.port_type {
            SerialPortType::UsbPort(info) => {
                let desc = match (&info.manufacturer, &info.product) {
                    (Some(m), Some(pr)) => format!("{m} {pr}"),
                    (None, Some(pr)) => pr.clone(),
                    (Some(m), None) => m.clone(),
                    (None, None) => "USB Serial".to_string(),
                };
                let friendly_label = format!(
                    "{} — {} ({:04X}:{:04X})",
                    p.port_name, desc, info.vid, info.pid
                );
                SerialPortSummary {
                    port_name: p.port_name,
                    friendly_label,
                    port_type: "usb".into(),
                    vid: Some(info.vid),
                    pid: Some(info.pid),
                    manufacturer: info.manufacturer,
                    product: info.product,
                    serial_number: info.serial_number,
                }
            }
            SerialPortType::BluetoothPort => SerialPortSummary {
                friendly_label: format!("{} — Bluetooth Serial", p.port_name),
                port_name: p.port_name,
                port_type: "bluetooth".into(),
                vid: None,
                pid: None,
                manufacturer: None,
                product: None,
                serial_number: None,
            },
            SerialPortType::PciPort => SerialPortSummary {
                friendly_label: format!("{} — PCI Serial", p.port_name),
                port_name: p.port_name,
                port_type: "pci".into(),
                vid: None,
                pid: None,
                manufacturer: None,
                product: None,
                serial_number: None,
            },
            SerialPortType::Unknown => SerialPortSummary {
                friendly_label: p.port_name.clone(),
                port_name: p.port_name,
                port_type: "unknown".into(),
                vid: None,
                pid: None,
                manufacturer: None,
                product: None,
                serial_number: None,
            },
        })
        .collect())
}

/// Enumerate all available serial ports on the system via `serialport 4.10`.
pub fn list_serial_ports() -> Result<Vec<SerialPortInfo>, TransportError> {
    let ports = serialport::available_ports()
        .map_err(|e| TransportError::Io(format!("failed to enumerate serial ports: {e}")))?;

    Ok(ports
        .into_iter()
        .map(|p| match p.port_type {
            SerialPortType::UsbPort(info) => SerialPortInfo {
                port_name: p.port_name,
                port_type: "usb".into(),
                manufacturer: info.manufacturer,
                product: info.product,
                serial_number: info.serial_number,
            },
            SerialPortType::BluetoothPort => SerialPortInfo {
                port_name: p.port_name,
                port_type: "bluetooth".into(),
                manufacturer: None,
                product: None,
                serial_number: None,
            },
            SerialPortType::PciPort => SerialPortInfo {
                port_name: p.port_name,
                port_type: "pci".into(),
                manufacturer: None,
                product: None,
                serial_number: None,
            },
            SerialPortType::Unknown => SerialPortInfo {
                port_name: p.port_name,
                port_type: "unknown".into(),
                manufacturer: None,
                product: None,
                serial_number: None,
            },
        })
        .collect())
}

/// Encode backspace bytes for serial consoles.
/// Regression guard #15 (#3325): when `byte_oriented_backspace` is enabled, emit one
/// `0x7F` (DEL) per UTF-8 wire byte of the erased character so multi-byte CJK devices do
/// not leave ghost bytes behind.
pub fn encode_serial_backspace(erased_char: char, byte_oriented_backspace: bool) -> Vec<u8> {
    let count = if byte_oriented_backspace {
        erased_char.len_utf8()
    } else {
        1
    };
    vec![0x7f; count]
}

/// Streaming credential matcher for callers that feed serial login prompts directly.
#[derive(Debug, Clone)]
pub struct SerialAutoLogin(TelnetAutoLogin);

impl SerialAutoLogin {
    pub fn new(username: Option<String>, password: Option<String>) -> Self {
        Self(TelnetAutoLogin::new(username, password))
    }

    pub fn note_wake_enter(&mut self) {
        self.0.handle_user_input("\r");
    }

    pub fn on_rx(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.0.feed_serial(data)
    }

    pub fn is_armed(&self) -> bool {
        self.0.has_unsent_credentials()
    }
}

/// Shared prompt matcher covering ASCII and full-width punctuation.
pub fn is_password_prompt(text: &str) -> bool {
    let trimmed = text.trim_end();
    if trimmed.is_empty() {
        return false;
    }
    let last_line = trimmed.lines().last().unwrap_or(trimmed).trim();
    let lower = last_line.to_ascii_lowercase();

    lower.ends_with("password:")
        || lower.ends_with("passphrase:")
        || lower.ends_with("passwd:")
        || lower.ends_with("password")
        || lower.contains("password for ")
        || lower.contains("sudo] password")
        || last_line.ends_with("密码：")
        || last_line.ends_with("密码:")
        || last_line.ends_with("口令：")
        || last_line.ends_with("口令:")
        || last_line.contains("请输入密码")
}

// Both OS handles must close before another attempt for this tab may open the port.
struct SerialDevice {
    port: Box<dyn SerialPort>,
    _lease: Option<Arc<tokio::sync::OwnedMutexGuard<()>>>,
}

/// Convert lone LF (`\n` not preceded by `\r`) to CRLF (`\r\n`) across chunk boundaries
/// to prevent the "staircase effect" in serial terminals (`04d2-125`).
pub fn normalize_serial_lf_to_crlf(bytes: &[u8], prev_was_cr: &mut bool) -> Bytes {
    if bytes.is_empty() {
        return Bytes::new();
    }
    if !bytes.contains(&b'\n') {
        *prev_was_cr = bytes.last().copied() == Some(b'\r');
        return Bytes::copy_from_slice(bytes);
    }
    let mut out = Vec::with_capacity(bytes.len() + 8);
    for &b in bytes {
        if b == b'\n' && !*prev_was_cr {
            out.push(b'\r');
        }
        out.push(b);
        *prev_was_cr = b == b'\r';
    }
    Bytes::from(out)
}

/// Real serial console transport backed by `serialport 4.10`.
pub struct SerialTransport {
    auto_login: Arc<Mutex<EncodedAutoLogin>>,
    session_id: String,
    events_rx: async_channel::Receiver<TransportEvent>,
    events_tx: async_channel::Sender<TransportEvent>,
    writer: SerialWriter,
    local_echo: bool,
    convert_lf_to_crlf: bool,
    display_prev_cr: Mutex<bool>,
    binary_transfer: Arc<AtomicBool>,
    line_delay_ms: u64,
    closed: Arc<AtomicBool>,
    paste_interrupt: tokio::sync::watch::Sender<u64>,
}

#[derive(Clone)]
enum SerialWriter {
    Physical(Arc<Mutex<SerialDevice>>),
    #[cfg(any(windows, test))]
    Pipe(async_channel::Sender<Bytes>),
}

impl SerialWriter {
    async fn send(&self, bytes: &[u8]) -> Result<(), TransportError> {
        match self {
            Self::Physical(port) => {
                let mut writer = port.lock();
                writer.port.write_all(bytes)?;
                writer.port.flush()?;
            }
            #[cfg(any(windows, test))]
            Self::Pipe(queue) => queue.send(Bytes::copy_from_slice(bytes)).await
                .map_err(|_| TransportError::Io("Serial pipe closed".into()))?,
        }
        Ok(())
    }
}

fn handle_login_output(bytes: &[u8], login: &Mutex<EncodedAutoLogin>, writer: &SerialWriter) {
    let reply = login.lock().feed_serial(bytes);
    if let Some(reply) = reply {
        match writer {
            SerialWriter::Physical(device) => {
                let mut writer = device.lock();
                let _ = writer.port.write_all(&reply);
                let _ = writer.port.flush();
            }
            #[cfg(any(windows, test))]
            SerialWriter::Pipe(queue) => { let _ = queue.try_send(Bytes::copy_from_slice(&reply)); }
        }
    }
}

impl SerialTransport {
    pub fn open(config: SerialConfig) -> Result<Self, TransportError> {
        Self::open_with_lease(config, None)
    }

    pub fn open_with_lease(
        config: SerialConfig,
        lease: Option<tokio::sync::OwnedMutexGuard<()>>,
    ) -> Result<Self, TransportError> {
        Self::open_inner(config, lease, false)
    }

    pub fn open_with_raw_output(
        config: SerialConfig,
        lease: Option<tokio::sync::OwnedMutexGuard<()>>,
    ) -> Result<Self, TransportError> {
        Self::open_inner(config, lease, true)
    }

    fn open_inner(
        config: SerialConfig,
        lease: Option<tokio::sync::OwnedMutexGuard<()>>,
        raw_output: bool,
    ) -> Result<Self, TransportError> {
        if netcatty_domain::protocol::is_windows_named_pipe_path(&config.port_name) {
            #[cfg(windows)]
            {
                tokio::runtime::Handle::try_current()
                    .map_err(|_| TransportError::Connect("A Tokio runtime is required for serial pipes".into()))?;
                let client = tokio::net::windows::named_pipe::ClientOptions::new()
                    .open(config.port_name.trim())?;
                return Ok(Self::open_pipe(client, config, lease, raw_output));
            }
            #[cfg(not(windows))]
            return Err(TransportError::Unsupported("Windows named pipes are only supported on Windows".into()));
        }
        #[cfg(windows)]
        if config.port_name.trim().starts_with(r"\\") &&
            !config.port_name.trim().starts_with(r"\\.\") {
            return Err(TransportError::Connect("Only local serial ports are supported".into()));
        }
        let data_bits = match config.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        };
        let parity = match config.parity {
            SerialParity::None => Parity::None,
            SerialParity::Odd => Parity::Odd,
            SerialParity::Even => Parity::Even,
            #[cfg(windows)]
            SerialParity::Mark | SerialParity::Space => Parity::Even,
        };
        let stop_bits = match config.stop_bits {
            SerialStopBits::One => StopBits::One,
            SerialStopBits::Two => StopBits::Two,
            #[cfg(windows)]
            SerialStopBits::OneAndHalf => StopBits::One,
        };
        let flow_control = match config.flow_control {
            SerialFlowControl::None => FlowControl::None,
            SerialFlowControl::Software => FlowControl::Software,
            SerialFlowControl::Hardware => FlowControl::Hardware,
        };

        let builder = serialport::new(&config.port_name, config.baud_rate)
            .data_bits(data_bits)
            .parity(parity)
            .stop_bits(stop_bits)
            .flow_control(flow_control)
            .timeout(Duration::from_millis(50));
        let open_error = |e| TransportError::Connect(format!("failed to open serial '{}': {e}", config.port_name));
        #[cfg(target_os = "linux")]
        let port: Box<dyn SerialPort> = {
            use std::os::fd::{AsRawFd, BorrowedFd};
            let tty = builder.open_native().map_err(open_error)?;
            // Electron uses an exclusive flock on the open file description. serialport
            // also sets a persistent TIOCEXCL flag on the device. Keep the flock while
            // allowing a fresh process to reopen a still-attached PTY after Netcatty exits.
            // SAFETY: tty owns this descriptor throughout the synchronous ioctl.
            let fd = unsafe { BorrowedFd::borrow_raw(tty.as_raw_fd()) };
            rustix::termios::ioctl_tiocnxcl(fd).map_err(|e| TransportError::Io(e.to_string()))?;
            Box::new(tty)
        };
        #[cfg(windows)]
        let port: Box<dyn SerialPort> = {
            let port = builder.open_native().map_err(open_error)?;
            windows_port::apply_extended_framing(&port, &config)?;
            Box::new(port)
        };
        #[cfg(not(any(target_os = "linux", windows)))]
        let port = builder.open().map_err(open_error)?;

        let reader_port = port
            .try_clone()
            .map_err(|e| TransportError::Io(format!("failed to clone serial port: {e}")))?;

        let lease = lease.map(Arc::new);
        let reader = SerialDevice { port: reader_port, _lease: lease.clone() };
        let writer = SerialWriter::Physical(Arc::new(Mutex::new(SerialDevice { port, _lease: lease })));
        let (events_tx, events_rx) = async_channel::bounded(512);
        let closed = Arc::new(AtomicBool::new(false));
        let _ = events_tx.try_send(TransportEvent::Status(SessionStatus::Connected));

        let auto_login = Arc::new(Mutex::new(EncodedAutoLogin::new(
            config.auto_login_username.clone(),
            config.auto_login_password.clone(),
            config.terminal_charset.as_deref(),
        )));
        let reader_login = Arc::clone(&auto_login);

        let events_tx_r = events_tx.clone();
        let closed_r = Arc::clone(&closed);
        let writer_r = writer.clone();
        let binary_transfer = Arc::new(AtomicBool::new(false));
        let reader_in_transfer = binary_transfer.clone();
        let convert_lf = config.convert_lf_to_crlf;
        std::thread::Builder::new()
            .name(format!("netcatty-serial-{}", config.session_id))
            .spawn(move || {
                let mut reader = reader;
                let mut buf = [0u8; 4096];
                let mut exit_code = 0;
                let mut prev_was_cr = false;
                while !closed_r.load(Ordering::Relaxed) {
                    match reader.port.read(&mut buf) {
                        Ok(0) => reader_login.lock().detector.serial_tick(),
                        Ok(n) => {
                            let bytes = Bytes::copy_from_slice(&buf[..n]);
                            let event = if raw_output || reader_in_transfer.load(Ordering::Acquire) {
                                TransportEvent::FileTransferOutput(bytes)
                            } else {
                                handle_login_output(&bytes, &reader_login, &writer_r);
                                let normalized = if convert_lf {
                                    normalize_serial_lf_to_crlf(&bytes, &mut prev_was_cr)
                                } else {
                                    bytes
                                };
                                TransportEvent::Output(normalized)
                            };
                            if events_tx_r.send_blocking(event).is_err() {
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::TimedOut => {
                            reader_login.lock().detector.serial_tick();
                        }
                        Err(err) => {
                            if !closed_r.load(Ordering::Relaxed) {
                                exit_code = 1;
                                let _ = events_tx_r
                                    .send_blocking(TransportEvent::Error(err.to_string()));
                            }
                            break;
                        }
                    }
                }
                let _ = events_tx_r.send_blocking(TransportEvent::Exited(
                    netcatty_domain::session_exit::SessionExit::Exited(Some(exit_code))
                ));
                let _ = events_tx_r
                    .send_blocking(TransportEvent::Status(SessionStatus::Disconnected));
            })
            .map_err(|e| TransportError::Io(format!("failed to spawn serial reader thread: {e}")))?;

        Ok(Self {
            auto_login,
            session_id: config.session_id,
            events_rx,
            events_tx,
            writer,
            local_echo: config.local_echo && config.line_mode != Some(true),
            convert_lf_to_crlf: config.convert_lf_to_crlf,
            display_prev_cr: Mutex::new(false),
            binary_transfer,
            line_delay_ms: config.line_delay_ms,
            closed,
            paste_interrupt: tokio::sync::watch::channel(0).0,
        })
    }
}

#[async_trait]
impl TerminalTransport for SerialTransport {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn events(&self) -> async_channel::Receiver<TransportEvent> {
        self.events_rx.clone()
    }

    fn set_file_transfer_active(&self, active: bool) {
        self.binary_transfer.store(active, Ordering::Release);
    }

    fn file_transfer_display_output(&self, bytes: Bytes) -> Bytes {
        if !bytes.is_empty() {
            handle_login_output(&bytes, &self.auto_login, &self.writer);
            if self.convert_lf_to_crlf {
                let mut prev_was_cr = self.display_prev_cr.lock();
                return normalize_serial_lf_to_crlf(&bytes, &mut prev_was_cr);
            }
        }
        bytes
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
        if self.closed.load(Ordering::Relaxed) {
            return Err(TransportError::Io("serial port closed".into()));
        }
        let binary = self.binary_transfer.load(Ordering::Acquire);
        if !binary && self.line_delay_ms > 0 && data.contains(&b'\n') {
            let mut interrupt_rx = self.paste_interrupt.subscribe();
            let _ = interrupt_rx.borrow_and_update();
            for line in data.split_inclusive(|&b| b == b'\n') {
                if self.closed.load(Ordering::Relaxed) {
                    return Err(TransportError::Io("serial port closed".into()));
                }
                if interrupt_rx.has_changed().unwrap_or(false) {
                    return Ok(());
                }
                self.writer.send(line).await?;
                if self.local_echo {
                    let echo = if self.convert_lf_to_crlf {
                        let mut prev = false;
                        normalize_serial_lf_to_crlf(line, &mut prev)
                    } else {
                        Bytes::copy_from_slice(line)
                    };
                    let _ = self.events_tx.try_send(TransportEvent::Output(echo));
                }
                tokio::select! {
                    biased;
                    _ = interrupt_rx.changed() => {
                        if self.closed.load(Ordering::Relaxed) {
                            return Err(TransportError::Io("serial port closed".into()));
                        }
                        return Ok(());
                    }
                    _ = tokio::time::sleep(Duration::from_millis(self.line_delay_ms)) => {}
                }
            }
            return Ok(());
        }

        self.writer.send(&data).await?;
        if !binary && self.local_echo {
            let echo = if self.convert_lf_to_crlf {
                let mut prev = false;
                normalize_serial_lf_to_crlf(&data, &mut prev)
            } else {
                data
            };
            let _ = self.events_tx.try_send(TransportEvent::Output(echo));
        }
        Ok(())
    }

    async fn resize(&self, _cols: u16, _rows: u16) -> Result<(), TransportError> {
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.paste_interrupt.send_modify(|gen| *gen = gen.wrapping_add(1));
        let device = match &self.writer {
            SerialWriter::Physical(device) => device,
            #[cfg(any(windows,test))]
            SerialWriter::Pipe(_) => return self.writer.send(&[3]).await,
        };
        let mut w = device.lock();
        let _ = w.port.set_break();
        std::thread::sleep(Duration::from_millis(50));
        let _ = w.port.clear_break();
        w.port.write_all(&[0x03])?;
        w.port.flush()?;
        Ok(())
    }

    async fn exec_one_shot(&self, _command: &str) -> Result<ExecOutput, TransportError> {
        Err(TransportError::Unsupported(
            "exec_one_shot is not supported on raw serial transports".into(),
        ))
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.stop();
        Ok(())
    }
}

impl SerialTransport {
    fn stop(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.paste_interrupt.send_modify(|gen| *gen = gen.wrapping_add(1));
        let _ = self
            .events_tx
            .try_send(TransportEvent::Status(SessionStatus::Disconnected));
        self.events_tx.close();
    }
}

impl Drop for SerialTransport {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------
// YMODEM File Transfer State Machine (CRC-16-CCITT, SOH 128B / STX 1024B)
// ---------------------------------------------------------------------------

pub const YMODEM_SOH: u8 = 0x01;
pub const YMODEM_STX: u8 = 0x02;
pub const YMODEM_EOT: u8 = 0x04;
pub const YMODEM_ACK: u8 = 0x06;
pub const YMODEM_NAK: u8 = 0x15;
pub const YMODEM_CAN: u8 = 0x18;
pub const YMODEM_CRC_REQ: u8 = b'C';

/// CRC-16/XMODEM (polynomial `0x1021`, initial `0x0000`) used by YMODEM.
pub fn crc16_xmodem(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Build a single YMODEM frame (`SOH` 128-byte or `STX` 1024-byte) with 2-byte big-endian CRC16.
pub fn build_ymodem_packet(seq: u8, payload: &[u8], use_1k: bool, pad_byte: u8) -> Vec<u8> {
    let block_len = if use_1k { 1024 } else { 128 };
    let header = if use_1k { YMODEM_STX } else { YMODEM_SOH };
    let mut block = vec![pad_byte; block_len];
    let copy_len = payload.len().min(block_len);
    block[..copy_len].copy_from_slice(&payload[..copy_len]);

    let crc = crc16_xmodem(&block);
    let mut frame = Vec::with_capacity(3 + block_len + 2);
    frame.push(header);
    frame.push(seq);
    frame.push(!seq);
    frame.extend_from_slice(&block);
    frame.push((crc >> 8) as u8);
    frame.push((crc & 0xff) as u8);
    frame
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YmodemSenderPhase {
    AwaitInitialC,
    AwaitHeaderAck,
    AwaitDataC,
    SendingData,
    AwaitEotNak,
    AwaitEotAck,
    AwaitBatchEndC,
    AwaitBatchEndAck,
    Completed,
    Aborted,
}

/// Sans-I/O YMODEM batch sender state machine for serial file transfers.
#[derive(Debug, Clone)]
pub struct YmodemSender {
    filename: String,
    mtime: u64,
    data: Vec<u8>,
    offset: usize,
    seq: u8,
    phase: YmodemSenderPhase,
    last_packet: Vec<u8>,
    retries: u8,
    header_requests: u8,
}

impl YmodemSender {
    pub fn new(filename: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            filename: filename.into(),
            mtime: 0,
            data,
            offset: 0,
            seq: 0,
            phase: YmodemSenderPhase::AwaitInitialC,
            last_packet: Vec::new(),
            retries: 0,
            header_requests: 0,
        }
    }

    pub fn with_modified_time(mut self, unix_seconds: u64) -> Self {
        self.mtime = unix_seconds;
        self
    }

    pub fn phase(&self) -> YmodemSenderPhase {
        self.phase
    }

    pub fn bytes_sent(&self) -> usize {
        self.offset.min(self.data.len())
    }

    /// Feed a single control byte from the receiver (`'C'`, `ACK`, `NAK`, `CAN`)
    /// and obtain the next wire packet to transmit.
    pub fn on_control_byte(&mut self, byte: u8) -> Result<Option<Vec<u8>>, TransportError> {
        if byte == YMODEM_CAN {
            self.phase = YmodemSenderPhase::Aborted;
            return Err(TransportError::Cancelled);
        }

        match self.phase {
            YmodemSenderPhase::AwaitInitialC => {
                if byte == YMODEM_CRC_REQ {
                    let mut header_payload = Vec::new();
                    header_payload.extend_from_slice(self.filename.as_bytes());
                    header_payload.push(0);
                    header_payload.extend_from_slice(format!("{} {:o} 100644", self.data.len(), self.mtime).as_bytes());
                    header_payload.push(0);
                    let pkt = build_ymodem_packet(0, &header_payload, header_payload.len() > 128, 0);
                    self.last_packet = pkt.clone();
                    self.phase = YmodemSenderPhase::AwaitHeaderAck;
                    return Ok(Some(pkt));
                }
            }
            YmodemSenderPhase::AwaitHeaderAck => {
                if byte == YMODEM_ACK {
                    if self.header_requests == 10 {
                        return self.retry_limit();
                    }
                    self.retries = 0;
                    self.phase = YmodemSenderPhase::AwaitDataC;
                } else if byte == YMODEM_NAK {
                    return self.retry_last();
                }
            }
            YmodemSenderPhase::AwaitDataC => {
                if byte == YMODEM_CRC_REQ {
                    self.seq = 1;
                    self.offset = 0;
                    if self.data.is_empty() {
                        self.phase = YmodemSenderPhase::AwaitEotNak;
                        self.last_packet = vec![YMODEM_EOT];
                        return Ok(Some(self.last_packet.clone()));
                    }
                    return Ok(Some(self.send_next_data_packet()));
                } else if byte == YMODEM_NAK {
                    self.header_requests += 1;
                    self.retries = 0;
                    self.phase = YmodemSenderPhase::AwaitHeaderAck;
                    return Ok(Some(self.last_packet.clone()));
                }
            }
            YmodemSenderPhase::SendingData => {
                if byte == YMODEM_ACK {
                    self.retries = 0;
                    let step = if self.last_packet.first() == Some(&YMODEM_STX) {
                        1024
                    } else {
                        128
                    };
                    self.offset = (self.offset + step).min(self.data.len());
                    if self.offset >= self.data.len() {
                        self.phase = YmodemSenderPhase::AwaitEotNak;
                        self.last_packet = vec![YMODEM_EOT];
                        return Ok(Some(vec![YMODEM_EOT]));
                    }
                    self.seq = self.seq.wrapping_add(1);
                    return Ok(Some(self.send_next_data_packet()));
                } else if byte == YMODEM_NAK {
                    return self.retry_last();
                }
            }
            YmodemSenderPhase::AwaitEotNak => {
                if byte == YMODEM_NAK {
                    self.phase = YmodemSenderPhase::AwaitEotAck;
                    self.last_packet = vec![YMODEM_EOT];
                    return Ok(Some(vec![YMODEM_EOT]));
                } else if byte == YMODEM_ACK {
                    self.phase = YmodemSenderPhase::AwaitBatchEndC;
                }
            }
            YmodemSenderPhase::AwaitEotAck => {
                if byte == YMODEM_ACK {
                    self.phase = YmodemSenderPhase::AwaitBatchEndC;
                }
            }
            YmodemSenderPhase::AwaitBatchEndC => {
                if byte == YMODEM_CRC_REQ {
                    let pkt = build_ymodem_packet(0, &[], false, 0);
                    self.last_packet = pkt.clone();
                    self.phase = YmodemSenderPhase::AwaitBatchEndAck;
                    return Ok(Some(pkt));
                }
            }
            YmodemSenderPhase::AwaitBatchEndAck => {
                if byte == YMODEM_ACK {
                    self.phase = YmodemSenderPhase::Completed;
                } else if byte == YMODEM_NAK {
                    return self.retry_last();
                }
            }
            YmodemSenderPhase::Completed | YmodemSenderPhase::Aborted => {}
        }
        Ok(None)
    }

    fn send_next_data_packet(&mut self) -> Vec<u8> {
        let remaining = &self.data[self.offset..];
        let pkt = build_ymodem_packet(self.seq, remaining, true, 0x1A);
        self.last_packet = pkt.clone();
        self.phase = YmodemSenderPhase::SendingData;
        pkt
    }

    fn retry_last(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        self.retries += 1;
        if self.retries >= 10 {
            return self.retry_limit();
        }
        Ok(Some(self.last_packet.clone()))
    }

    fn retry_limit(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        self.phase = YmodemSenderPhase::Aborted;
        Err(TransportError::Protocol("YMODEM max retries exceeded".into()))
    }
}

/// Validate and parse a received YMODEM data/header frame, returning `(seq, payload)`.
pub fn verify_ymodem_packet(frame: &[u8]) -> Result<(u8, &[u8]), TransportError> {
    if frame.len() < 5 {
        return Err(TransportError::Protocol("YMODEM packet too short".into()));
    }
    let block_len = match frame[0] {
        YMODEM_SOH => 128,
        YMODEM_STX => 1024,
        other => {
            return Err(TransportError::Protocol(format!(
                "unexpected YMODEM header byte 0x{other:02x}"
            )));
        }
    };
    if frame.len() != 3 + block_len + 2 {
        return Err(TransportError::Protocol("YMODEM packet length mismatch".into()));
    }
    let seq = frame[1];
    let inv = frame[2];
    if seq != !inv {
        return Err(TransportError::Protocol("YMODEM sequence complement mismatch".into()));
    }
    let payload = &frame[3..3 + block_len];
    let expected_crc = u16::from_be_bytes([frame[3 + block_len], frame[4 + block_len]]);
    let actual_crc = crc16_xmodem(payload);
    if expected_crc != actual_crc {
        return Err(TransportError::Protocol("YMODEM CRC16 mismatch".into()));
    }
    Ok((seq, payload))
}

#[cfg(test)]
#[path = "serial_tests.rs"]
mod tests;
