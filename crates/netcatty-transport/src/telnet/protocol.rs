use super::*;

// RFC 854 Telnet command bytes
pub const IAC: u8 = 255;
pub const DONT: u8 = 254;
pub const DO: u8 = 253;
pub const WONT: u8 = 252;
pub const WILL: u8 = 251;
pub const SB: u8 = 250;
pub const SE: u8 = 240;
pub const IP: u8 = 244; // Interrupt Process

// Common Telnet option codes
pub const OPT_ECHO: u8 = 1;
pub const OPT_SGA: u8 = 3; // Suppress Go Ahead
pub const OPT_TTYPE: u8 = 24; // Terminal Type (RFC 1091)
pub const OPT_NAWS: u8 = 31; // Negotiate About Window Size (RFC 1073)

pub(super) const TTYPE_IS: u8 = 0;
pub(super) const TTYPE_SEND: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ParserState {
    Normal,
    Iac,
    Cmd(u8),
    Subnegotiation,
    SubnegotiationIac,
}

/// Stateful RFC 854/855/858 IAC / NAWS / TTYPE protocol parser & direction-aware negotiator
/// (`electron/bridges/telnetProtocol.cjs`).
#[derive(Debug)]
pub struct TelnetProtocol {
    pub(super) state: ParserState,
    pub(super) sub_buf: Vec<u8>,
    display_ended_in_cr: bool,
    pub term_type: String,
    pub cols: u16,
    pub rows: u16,
    pub server_echo: bool,
    pub local_echo: bool,
    pub naws_enabled: bool,
    pub(super) pending_do_requests: HashSet<u8>,
    pub(super) pending_will_requests: HashSet<u8>,
    pub(super) enabled_remote_options: HashSet<u8>,
    pub(super) enabled_local_options: HashSet<u8>,
    pub(super) pending_echo_events: Vec<(bool, bool)>,
}

impl TelnetProtocol {
    pub fn new(term_type: String, cols: u16, rows: u16) -> Self {
        Self {
            state: ParserState::Normal,
            sub_buf: Vec::new(),
            display_ended_in_cr: false,
            term_type,
            cols,
            rows,
            // Match Electron `telnetSession.cjs:66-67`: remote echo defaults on, local echo off.
            server_echo: true,
            local_echo: false,
            naws_enabled: false,
            pending_do_requests: HashSet::new(),
            pending_will_requests: HashSet::new(),
            enabled_remote_options: HashSet::new(),
            enabled_local_options: HashSet::new(),
            pending_echo_events: Vec::new(),
        }
    }

    pub fn take_echo_events(&mut self) -> Vec<(bool, bool)> {
        std::mem::take(&mut self.pending_echo_events)
    }

    pub(super) fn normalize_display(&mut self, data: &[u8]) -> Vec<u8> {
        // Emit CR immediately. Only the next data byte can be its NVT padding.
        let skip = self.display_ended_in_cr && data.first() == Some(&0);
        if let Some(&last) = data.last() {
            self.display_ended_in_cr = last == b'\r';
        }
        normalize_nvt_rx(&data[usize::from(skip)..])
    }

    /// Proactive client option negotiation matching `createTelnetNegotiator().start()`:
    /// sends `DO SUPPRESS_GO_AHEAD`, `WILL TERMINAL_TYPE`, `WILL NAWS` and tracks
    /// pending directions to prevent duplicate/ack reply loops (`11b4-072`).
    pub fn start_negotiation(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9);
        self.request_option(DO, OPT_SGA, &mut out);
        self.request_option(WILL, OPT_TTYPE, &mut out);
        self.request_option(WILL, OPT_NAWS, &mut out);
        out
    }

    pub(super) fn request_option(&mut self, cmd: u8, opt: u8, out: &mut Vec<u8>) {
        if cmd == DO {
            self.pending_do_requests.insert(opt);
        } else if cmd == WILL {
            self.pending_will_requests.insert(opt);
        }
        out.extend_from_slice(&[IAC, cmd, opt]);
    }

    pub fn pending_do_count(&self) -> usize {
        self.pending_do_requests.len()
    }

    pub fn pending_will_count(&self) -> usize {
        self.pending_will_requests.len()
    }

    /// Process raw bytes from the Telnet TCP socket.
    /// Returns `(clean_terminal_output, outbound_iac_responses)`.
    pub fn process_rx(&mut self, data: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut out = Vec::with_capacity(data.len());
        let mut reply = Vec::new();

        for &b in data {
            match self.state {
                ParserState::Normal => {
                    if b == IAC {
                        self.state = ParserState::Iac;
                    } else {
                        out.push(b);
                    }
                }
                ParserState::Iac => match b {
                    IAC => {
                        out.push(IAC);
                        self.state = ParserState::Normal;
                    }
                    WILL | WONT | DO | DONT => {
                        self.state = ParserState::Cmd(b);
                    }
                    SB => {
                        self.sub_buf.clear();
                        self.state = ParserState::Subnegotiation;
                    }
                    _ => {
                        // NOP / GA / AYT / etc.
                        self.state = ParserState::Normal;
                    }
                },
                ParserState::Cmd(cmd) => {
                    self.handle_option(cmd, b, &mut reply);
                    self.state = ParserState::Normal;
                }
                ParserState::Subnegotiation => {
                    if b == IAC {
                        self.state = ParserState::SubnegotiationIac;
                    } else if self.sub_buf.len() < 1024 {
                        self.sub_buf.push(b);
                    }
                }
                ParserState::SubnegotiationIac => {
                    if b == SE {
                        self.handle_subnegotiation(&mut reply);
                        self.sub_buf.clear();
                        self.state = ParserState::Normal;
                    } else if b == IAC {
                        if self.sub_buf.len() < 1024 {
                            self.sub_buf.push(IAC);
                        }
                        self.state = ParserState::Subnegotiation;
                    } else {
                        self.sub_buf.clear();
                        self.state = ParserState::Normal;
                    }
                }
            }
        }

        (out, reply)
    }

    pub(super) fn handle_option(&mut self, cmd: u8, opt: u8, reply: &mut Vec<u8>) {
        let mut acknowledges_our_request = false;
        if (cmd == WILL || cmd == WONT) && self.pending_do_requests.remove(&opt) {
            acknowledges_our_request = true;
        } else if (cmd == DO || cmd == DONT) && self.pending_will_requests.remove(&opt) {
            acknowledges_our_request = true;
        }

        match cmd {
            WILL => {
                let supported = opt == OPT_SGA || opt == OPT_ECHO;
                let was_enabled = self.enabled_remote_options.contains(&opt);
                if supported {
                    self.enabled_remote_options.insert(opt);
                }
                if opt == OPT_ECHO {
                    self.server_echo = true;
                    if self.enabled_local_options.remove(&opt) {
                        self.local_echo = false;
                        reply.extend_from_slice(&[IAC, WONT, opt]);
                    }
                    self.pending_echo_events
                        .push((self.server_echo, self.local_echo));
                }
                if !acknowledges_our_request {
                    if supported && !was_enabled {
                        reply.extend_from_slice(&[IAC, DO, opt]);
                    } else if !supported {
                        reply.extend_from_slice(&[IAC, DONT, opt]);
                    }
                }
            }
            DO => {
                let was_enabled = self.enabled_local_options.contains(&opt);
                if opt == OPT_NAWS {
                    self.enabled_local_options.insert(opt);
                    self.naws_enabled = true;
                    if !acknowledges_our_request && !was_enabled {
                        reply.extend_from_slice(&[IAC, WILL, opt]);
                    }
                    if !was_enabled {
                        reply.extend_from_slice(&encode_naws(self.cols, self.rows));
                    }
                } else if opt == OPT_ECHO {
                    self.enabled_local_options.insert(opt);
                    if !acknowledges_our_request && !was_enabled {
                        reply.extend_from_slice(&[IAC, WILL, opt]);
                    }
                    if !was_enabled {
                        self.local_echo = true;
                        self.pending_echo_events
                            .push((self.server_echo, self.local_echo));
                    }
                } else if opt == OPT_TTYPE || opt == OPT_SGA {
                    self.enabled_local_options.insert(opt);
                    if !acknowledges_our_request && !was_enabled {
                        reply.extend_from_slice(&[IAC, WILL, opt]);
                    }
                } else if !acknowledges_our_request {
                    reply.extend_from_slice(&[IAC, WONT, opt]);
                }
            }
            DONT => {
                let was_enabled = self.enabled_local_options.remove(&opt);
                if opt == OPT_NAWS {
                    self.naws_enabled = false;
                }
                if opt == OPT_ECHO && was_enabled {
                    self.local_echo = false;
                    self.pending_echo_events
                        .push((self.server_echo, self.local_echo));
                }
                if !acknowledges_our_request
                    && (was_enabled || self.pending_will_requests.contains(&opt))
                {
                    reply.extend_from_slice(&[IAC, WONT, opt]);
                }
            }
            WONT => {
                let was_enabled = self.enabled_remote_options.remove(&opt);
                if opt == OPT_ECHO {
                    self.server_echo = false;
                    self.pending_echo_events
                        .push((self.server_echo, self.local_echo));
                }
                if !acknowledges_our_request && was_enabled {
                    reply.extend_from_slice(&[IAC, DONT, opt]);
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_subnegotiation(&self, reply: &mut Vec<u8>) {
        if self.sub_buf.len() >= 2 && self.sub_buf[0] == OPT_TTYPE && self.sub_buf[1] == TTYPE_SEND
        {
            reply.extend_from_slice(&[IAC, SB, OPT_TTYPE, TTYPE_IS]);
            for &b in self.term_type.as_bytes() {
                if b == IAC {
                    reply.push(IAC);
                }
                reply.push(b);
            }
            reply.extend_from_slice(&[IAC, SE]);
        }
    }
}

/// Encode an RFC 1073 NAWS subnegotiation frame, escaping any `0xFF` bytes
/// and falling back to `80x24` when a dimension is `0` (`telnetProtocol.cjs:291-292`).
pub fn encode_naws(cols: u16, rows: u16) -> Vec<u8> {
    let safe_cols = if cols == 0 { 80 } else { cols };
    let safe_rows = if rows == 0 { 24 } else { rows };
    let mut out = vec![IAC, SB, OPT_NAWS];
    for b in safe_cols.to_be_bytes().into_iter().chain(safe_rows.to_be_bytes()) {
        out.push(b);
        if b == IAC {
            out.push(IAC);
        }
    }
    out.extend_from_slice(&[IAC, SE]);
    out
}

/// Normalize outgoing text to RFC 854 Telnet NVT newlines (`11b4-069`):
/// bare `\r` (not followed by `\n` or `\0`) -> `\r\n`, bare `\n` (not preceded by `\r`) -> `\r\n`,
/// preserving existing `\r\n` and `\r\0` sequences without double-expansion.
pub fn normalize_nvt_newlines(data: &str) -> String {
    if data.is_empty() {
        return String::new();
    }
    let bytes = data.as_bytes();
    let mut out = String::with_capacity(data.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        let ch = data[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        if ch == '\r' {
            let next = bytes.get(i + 1).copied();
            if next == Some(b'\n') {
                out.push_str("\r\n");
                i += 2;
                continue;
            } else if next == Some(0) {
                out.push('\r');
                out.push('\0');
                i += 2;
                continue;
            } else {
                out.push_str("\r\n");
                i += 1;
                continue;
            }
        } else if ch == '\n' {
            out.push_str("\r\n");
            i += 1;
            continue;
        }
        out.push(ch);
        i += ch_len;
    }
    out
}

/// Byte-level RFC 854 NVT newline normalization for already charset-encoded
/// ASCII-superset terminal inputs (`GB18030`, `Shift_JIS`, `Big5`, etc.).
pub fn normalize_nvt_newlines_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() || (!bytes.contains(&b'\r') && !bytes.contains(&b'\n')) {
        return bytes.to_vec();
    }
    let mut out = Vec::with_capacity(bytes.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                let next = bytes.get(i + 1).copied();
                if next == Some(b'\n') {
                    out.extend_from_slice(b"\r\n");
                    i += 2;
                } else if next == Some(0) {
                    out.extend_from_slice(b"\r\0");
                    i += 2;
                } else {
                    out.extend_from_slice(b"\r\n");
                    i += 1;
                }
            }
            b'\n' => {
                out.extend_from_slice(b"\r\n");
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

/// Escape user bytes for Telnet NVT transmission (double `0xFF`).
pub fn encode_telnet_tx(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + 4);
    for &b in input {
        if b == IAC {
            out.push(IAC);
            out.push(IAC);
        } else {
            out.push(b);
        }
    }
    out
}

/// Normalize NVT `\r\0` sequences into bare `\r`.
pub fn normalize_nvt_rx(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'\r' && i + 1 < input.len() && input[i + 1] == 0 {
            out.push(b'\r');
            i += 2;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

pub(super) const AUTO_LOGIN_DEFAULT_TIMEOUT_MS: u64 = 60_000;
pub(super) const AUTO_LOGIN_TAIL_CHAR_LIMIT: usize = 2048;

pub(super) fn strip_ansi_sequences(text: &str) -> String {
    static ANSI_RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\x1b(?:[@-Z\\-_]|\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1b\\))")
            .expect("valid ansi regex")
    });
    ANSI_RE.replace_all(text, "").into_owned()
}

/// Safely truncates `s` to its last `max_chars` Unicode scalar values without
/// ever slicing inside a multi-byte UTF-8 character (`11b4-066`).
pub fn safe_unicode_tail(s: &str, max_chars: usize) -> &str {
    if max_chars == 0 {
        return "";
    }
    match s.char_indices().rev().nth(max_chars.saturating_sub(1)) {
        Some((idx, _)) => &s[idx..],
        None => s,
    }
}

pub(super) fn normalize_prompt_tail(text: &str) -> String {
    let stripped = strip_ansi_sequences(text).replace('\r', "\n");
    let mut out = String::with_capacity(stripped.len());
    for (idx, line) in stripped.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line.trim_end_matches([' ', '\t']));
    }
    out
}

pub(super) fn last_prompt_line(text: &str) -> String {
    let normalized = normalize_prompt_tail(text);
    let last = normalized.rsplit('\n').next().unwrap_or("");
    safe_unicode_tail(last, 320).to_string()
}

pub(super) fn prompt_lines(text: &str) -> Vec<String> {
    normalize_prompt_tail(text)
        .split('\n')
        .map(|l| safe_unicode_tail(l, 320).to_string())
        .collect()
}

pub(super) fn is_last_login_line(line: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[\s(\[])(?:last|previous)\s+login(?:\s*[:：>])?\s*$")
            .expect("valid last-login regex")
    });
    RE.is_match(line)
}

pub(super) fn is_username_line(line: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:^|[^A-Za-z0-9])(?:user\s*name|username|login|logon|account|userid|user\s*id|user|\u{7528}\u{6237}\u{540d}|\u{5e10}\u{53f7}|\u{8d26}\u{53f7}|\u{767b}\u{5f55}|\u{767b}\u{5165})(?:\s*[:：>])?\s*$",
        )
        .expect("valid username regex")
    });
    !is_last_login_line(line) && RE.is_match(line)
}

pub(super) fn is_password_line(line: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:^|[^A-Za-z0-9])(?:password|passwd|passcode|passphrase|pass\s*phrase|pin|\u{5bc6}\u{7801}|\u{53e3}\u{4ee4})(?:\s*[:：>])?\s*$",
        )
        .expect("valid password regex")
    });
    RE.is_match(line)
}

pub fn is_continue_prompt(text: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?:press|hit)\s+(?:[<\[(]?\s*)?(?:return|enter|any\s+key|space)\b(?:\s*[>\]\)])?.*(?:continue|get\s+started|start|begin|started)?\.?\s*$",
        )
        .expect("valid continue regex")
    });
    RE.is_match(&last_prompt_line(text))
}

pub fn is_username_prompt(text: &str) -> bool {
    is_username_line(&last_prompt_line(text))
}

pub fn is_telnet_password_prompt(text: &str) -> bool {
    is_password_line(&last_prompt_line(text))
}

pub fn is_command_prompt(text: &str) -> bool {
    let line = last_prompt_line(text);
    let trimmed = line.trim_end();
    if trimmed.is_empty() || trimmed.chars().count() > 200 {
        return false;
    }
    if is_last_login_line(trimmed)
        || is_username_line(trimmed)
        || is_password_line(trimmed)
        || is_continue_prompt(trimmed)
    {
        return false;
    }
    matches!(trimmed.chars().last(), Some('$' | '#' | '>'))
}

pub(super) fn has_username_prompt_before_password(text: &str) -> bool {
    let lines = prompt_lines(text);
    let Some(last_pw_idx) = lines.iter().rposition(|l| is_password_line(l)) else {
        return false;
    };
    lines[..last_pw_idx].iter().any(|l| is_username_line(l))
}

/// Bare CR/LF used to wake a silent console before `login:` appears (`11b4-062`).
pub fn is_auto_login_wake_input(data: &str) -> bool {
    !data.is_empty() && data.bytes().all(|b| b == b'\r' || b == b'\n')
}

