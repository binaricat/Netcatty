use super::*;

/// Official constants from `components/terminal/connectionProgress.ts`.
pub const CONNECTION_PROGRESS_START: u8 = 5;
pub const CONNECTION_PROGRESS_CAP: u8 = 95;
pub const MAX_CONNECTION_PROGRESS_LOGS: usize = 300;

/// Official `advanceIndeterminateConnectionProgress` (`connectionProgress.ts:5-11`).
pub fn advance_indeterminate_connection_progress(current: u8) -> u8 {
    advance_connection_display(f32::from(current)).round() as u8
}

pub(crate) fn advance_connection_display(current: f32) -> f32 {
    let limit = f32::from(CONNECTION_PROGRESS_CAP);
    if current >= limit { return current; }
    (current + ((limit - current) * 0.15).max(1.)).min(limit)
}


/// Official `resolveHopConnectionProgress` (`connectionProgress.ts:13-16`).
pub fn resolve_hop_connection_progress(hop: u32, total_hops: u32) -> u8 {
    let total = total_hops.max(1) as f64;
    let current = hop.min(total_hops.max(1)) as f64;
    let raw = ((current / total) * 80.0).round() as u32 + 10;
    raw.min(90) as u8
}

/// Official `advanceMonotonicConnectionProgress` (`connectionProgress.ts:18-19`).
pub fn advance_monotonic_connection_progress(current: u8, next: u8) -> u8 {
    current.max(next)
}

/// Official `capConnectionProgressLogs` (`connectionProgress.ts:21-24`).
pub fn cap_connection_progress_logs(logs: Vec<String>) -> Vec<String> {
    if logs.len() <= MAX_CONNECTION_PROGRESS_LOGS {
        return logs;
    }
    let start = logs.len() - MAX_CONNECTION_PROGRESS_LOGS;
    logs[start..].to_vec()
}

/// Official `domain/sshConnectionTimeouts.ts` + `components/terminal/connectionTimeouts.ts` defaults.
pub const DEFAULT_SSH_TCP_CONNECT_TIMEOUT_SECONDS: u32 = 20;
pub const DEFAULT_SSH_AUTH_READY_TIMEOUT_SECONDS: u32 = 120;
pub const MAX_SSH_CONNECTION_TIMEOUT_SECONDS: u32 = 3600;
pub const SSH_TCP_CONNECT_TIMEOUT_MS: u64 =
    (DEFAULT_SSH_TCP_CONNECT_TIMEOUT_SECONDS as u64) * 1000;
pub const SSH_AUTH_READY_TIMEOUT_MS: u64 =
    (DEFAULT_SSH_AUTH_READY_TIMEOUT_SECONDS as u64) * 1000;

/// Official `resolveHostSshConnectionTimeouts` (`domain/sshConnectionTimeouts.ts:25-36`).
pub fn resolve_host_ssh_connection_timeouts(
    tcp_connect_seconds: Option<u32>,
    auth_ready_seconds: Option<u32>,
) -> (u32, u32) {
    let normalize = |val: Option<u32>, fallback: u32| -> u32 {
        match val {
            Some(v) if (1..=MAX_SSH_CONNECTION_TIMEOUT_SECONDS).contains(&v) => v,
            _ => fallback,
        }
    };
    (
        normalize(tcp_connect_seconds, DEFAULT_SSH_TCP_CONNECT_TIMEOUT_SECONDS),
        normalize(auth_ready_seconds, DEFAULT_SSH_AUTH_READY_TIMEOUT_SECONDS),
    )
}

/// Official `shouldShowConnectionDialog` (`components/terminal/TerminalView.tsx:1388-1445`, `04b-374`):
/// skips showing the blocking connection dialog during initial `Connecting` for `local` and `serial`
/// sessions while always showing inline auth / host-key prompts or disconnected/error states (unless dismissed).
pub fn should_show_connection_dialog(
    status: SessionStatus,
    protocol: &str,
    is_inline_conn_prompt: bool,
    dismissed: bool,
    has_non_inline_prompt: bool,
) -> bool {
    if is_inline_conn_prompt {
        return true;
    }
    let p = protocol.trim().to_ascii_lowercase();
    let is_local_or_serial = p == "local" || p == "serial";
    if matches!(status, SessionStatus::Connecting | SessionStatus::Reconnecting) {
        return !is_local_or_serial;
    }
    matches!(status, SessionStatus::Disconnected | SessionStatus::Error)
        && !dismissed
        && !has_non_inline_prompt
}

/// Official `KeyboardInteractiveModal.tsx:43-53`: clean the last meaningful line of a server prompt.
pub fn keyboard_interactive_field_label(prompt: &str, fallback: &str) -> String {
    let last = prompt
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .next_back()
        .unwrap_or("");
    let trimmed_prefix = last.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, '|' | '｜' | '>' | '•' | '*' | '-')
    });
    let trimmed_suffix = trimmed_prefix
        .trim_end()
        .trim_end_matches(|c: char| matches!(c, ':' | '：'))
        .trim();
    let unwrapped = if trimmed_suffix.starts_with('[')
        && trimmed_suffix.ends_with(']')
        && trimmed_suffix.len() >= 2
    {
        trimmed_suffix[1..trimmed_suffix.len() - 1].trim()
    } else {
        trimmed_suffix
    };
    if unwrapped.is_empty() {
        fallback.to_string()
    } else {
        unwrapped.to_string()
    }
}

/// Official `KeyboardInteractiveModal.tsx:62-87`: deduplicated server guidance excluding field labels.
pub fn keyboard_interactive_guidance(
    name: &str,
    hostname: Option<&str>,
    instructions: &str,
    prompts: &[(String, bool)],
) -> String {
    use std::collections::HashSet;
    let guidance_keys = |text: &str| -> Vec<String> {
        let mut keys = Vec::new();
        let trimmed = text.trim().to_lowercase();
        if !trimmed.is_empty() {
            keys.push(trimmed);
        }
        let label = keyboard_interactive_field_label(text, "").to_lowercase();
        if !label.is_empty() && !keys.contains(&label) {
            keys.push(label);
        }
        keys
    };

    let mut label_keys: HashSet<String> = HashSet::new();
    let mut prompt_prefix_lines: Vec<String> = Vec::new();
    for (p, _) in prompts {
        let parts: Vec<&str> = p.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if let Some((last, prefix)) = parts.split_last() {
            for k in guidance_keys(last) {
                label_keys.insert(k);
            }
            for line in prefix {
                prompt_prefix_lines.push((*line).to_string());
            }
        }
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut lines: Vec<String> = Vec::new();
    let mut push_line = |text: &str| {
        let line = text.trim().trim_start_matches('|').trim();
        if line.is_empty() {
            return;
        }
        let keys = guidance_keys(line);
        if keys.iter().any(|k| label_keys.contains(k) || seen.contains(k)) {
            return;
        }
        for k in keys {
            seen.insert(k);
        }
        lines.push(line.to_string());
    };

    let host_lower = hostname.unwrap_or("").trim().to_lowercase();
    let name_trimmed = name.trim();
    if !name_trimmed.is_empty() && name_trimmed.to_lowercase() != host_lower {
        push_line(name_trimmed);
    }
    for part in instructions.lines() {
        push_line(part);
    }
    for part in &prompt_prefix_lines {
        push_line(part);
    }
    lines.join("\n")
}

/// Official `isAPasswordPrompt` (`KeyboardInteractiveModal.tsx:89-124`, `04b-088`):
/// matches non-echo prompts containing `password`/`passwd` while excluding OTP/2FA/secondary/EDR fields.
pub fn is_a_password_prompt(prompt: &str, echo: bool) -> bool {
    if echo {
        return false;
    }
    let lower = prompt.to_lowercase();
    if !lower.contains("password") && !lower.contains("passwd") {
        return false;
    }
    const EXCLUDED: &[&str] = &[
        "one-time",
        "otp",
        "verification",
        "token",
        "code",
        "passcode",
        "2fa",
        "mfa",
        "two-factor",
        "two factor",
        "multi-factor",
        "multi factor",
        "second factor",
        "secondary password",
        "secondary authentication",
        "second password",
        "additional password",
        "re-enter password",
        "reenter password",
        "confirm password",
        "edr",
        "duo",
    ];
    !EXCLUDED.iter().any(|kw| lower.contains(kw))
}

/// First index matching `is_a_password_prompt` (`KeyboardInteractiveModal.tsx:175-178`).
pub fn first_password_prompt_index(prompts: &[(String, bool)]) -> Option<usize> {
    prompts
        .iter()
        .position(|(text, echo)| is_a_password_prompt(text, *echo))
}

/// Official `TotpFillPlacement` (`KeyboardInteractiveModal.tsx:136-159`, `04b-089`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpFillPlacement {
    Preferred,
    Available,
    Hidden,
}

/// Official `totpFillPlacement` (`KeyboardInteractiveModal.tsx:144-152` + `domain/totpPrompt.shared.cjs`).
pub fn totp_fill_placement(prompt: &str, echo: bool) -> TotpFillPlacement {
    use std::sync::OnceLock;
    static NON_TOTP_RE: OnceLock<Regex> = OnceLock::new();
    static OTP_RE: OnceLock<Regex> = OnceLock::new();
    static PASS_WORD_RE: OnceLock<Regex> = OnceLock::new();

    let non_totp = NON_TOTP_RE.get_or_init(|| {
        Regex::new(r"(?i)SMS|EMAIL|RADIUS|PASSKEY|MFA_CUSTOM|短信|邮件|郵件|Option>|\[Y/n\]")
            .expect("valid NON_TOTP_PROMPT regex")
    });
    let otp = OTP_RE.get_or_init(|| {
        Regex::new(r"(?i)otp|one[-\s]?time|totp|verification|passcode|authenticator|\bmfa\b|\b2fa\b|two[-\s]?factor|验证码|驗證碼|动态口令|動態口令|二次认证|二次認證|二次验证|二次驗證")
            .expect("valid OTP_PROMPT regex")
    });
    let pass_word = PASS_WORD_RE
        .get_or_init(|| Regex::new(r"(?i)\b(password|passwd|passphrase)\b").expect("valid regex"));

    let raw_last = prompt
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .next_back()
        .unwrap_or("");
    let label = keyboard_interactive_field_label(prompt, "");
    if label.is_empty() || non_totp.is_match(raw_last) || non_totp.is_match(&label) {
        return TotpFillPlacement::Hidden;
    }
    if otp.is_match(&label) {
        return TotpFillPlacement::Preferred;
    }
    if is_a_password_prompt(&label, echo) || pass_word.is_match(&label) {
        return TotpFillPlacement::Hidden;
    }
    TotpFillPlacement::Available
}

/// Official `visibleTotpFillPlacements` (`KeyboardInteractiveModal.tsx:154-159`).
pub fn visible_totp_fill_placements(prompts: &[(String, bool)]) -> Vec<TotpFillPlacement> {
    let placements: Vec<TotpFillPlacement> = prompts
        .iter()
        .map(|(text, echo)| totp_fill_placement(text, *echo))
        .collect();
    if placements.contains(&TotpFillPlacement::Preferred) {
        placements
            .into_iter()
            .map(|p| {
                if p == TotpFillPlacement::Preferred {
                    p
                } else {
                    TotpFillPlacement::Hidden
                }
            })
            .collect()
    } else {
        placements
    }
}

/// Official `FidoPromptModal.tsx:57-58` + `:48` pure helpers (`04b-078`, `04b-081`).
pub fn fido_has_pin_and_touch(kind: FidoPromptKind, message: Option<&str>) -> bool {
    if matches!(kind, FidoPromptKind::Touch | FidoPromptKind::Confirm) {
        return false;
    }
    let lower = message.unwrap_or("").to_lowercase();
    lower.contains("user presence") || lower.contains("touch") || lower.contains("tap")
}

pub fn fido_is_error_prompt(message: Option<&str>) -> bool {
    let lower = message.unwrap_or("").to_lowercase();
    const ERR_TERMS: &[&str] = &[
        "incorrect",
        "invalid",
        "wrong",
        "failed",
        "retries",
        "attempts",
        "错误",
        "錯誤",
        "剩余",
        "剩餘",
    ];
    ERR_TERMS.iter().any(|t| lower.contains(t))
}

pub fn fido_can_submit(
    kind: FidoPromptKind,
    notification_only: bool,
    is_submitting: bool,
    pin: &str,
) -> bool {
    if notification_only || is_submitting {
        return false;
    }
    let is_touch = matches!(kind, FidoPromptKind::Touch | FidoPromptKind::Confirm);
    let is_recovery = kind == FidoPromptKind::Recovery;
    is_touch || is_recovery || !pin.is_empty()
}

/// Official `hasConnectionPassedTcpDial` (`connectionTimeouts.ts:57-63`).
pub fn has_connection_passed_tcp_dial(status: &str) -> bool {
    matches!(
        status,
        "tcp-connected" | "authenticating" | "authenticated" | "connected" | "shell"
    )
}

/// Official `shouldRunConnectionTimeout` (`connectionTimeouts.ts:65-73`).
#[allow(clippy::too_many_arguments)]
pub fn should_run_connection_timeout(
    status: SessionStatus,
    needs_auth: bool,
    is_local: bool,
    is_serial: bool,
    needs_host_key: bool,
    is_awaiting_user_input: bool,
    is_waiting_for_auto_reconnect: bool,
) -> bool {
    status == SessionStatus::Connecting
        && !needs_auth
        && !is_local
        && !is_serial
        && !needs_host_key
        && !is_awaiting_user_input
        && !is_waiting_for_auto_reconnect
}

/// Official `getConnectionTimeoutMs` (`connectionTimeouts.ts:45-55`).
pub fn get_connection_timeout_ms(
    has_ssh_tcp_connect_progress: bool,
    is_connection_past_tcp_dial: bool,
    tcp_connect_timeout_ms: Option<u64>,
    auth_ready_timeout_ms: Option<u64>,
) -> u64 {
    let tcp_ms = tcp_connect_timeout_ms.unwrap_or(SSH_TCP_CONNECT_TIMEOUT_MS);
    let auth_ms = auth_ready_timeout_ms.unwrap_or(SSH_AUTH_READY_TIMEOUT_MS);
    if !has_ssh_tcp_connect_progress {
        return SSH_AUTH_READY_TIMEOUT_MS;
    }
    if is_connection_past_tcp_dial {
        auth_ms
    } else {
        tcp_ms
    }
}

/// Keep Electron's UTF-16 budget without splitting a Unicode scalar. A byte
/// offset into the oldest block avoids copying a whole block per keystroke.
#[derive(Debug, Clone)]
pub struct ConnectionLogBuffer {
    max_chars: usize,
    block_size: usize,
    sealed: VecDeque<(String, usize)>,
    head: usize,
    retained: usize,
    active: String,
    active_chars: usize,
}

impl ConnectionLogBuffer {
    pub fn new(max_chars: usize, block_size: usize) -> Self {
        Self {
            max_chars,
            block_size: block_size.max(1),
            sealed: VecDeque::new(),
            head: 0,
            retained: 0,
            active: String::new(),
            active_chars: 0,
        }
    }

    pub fn append(&mut self, chunk: &str) {
        if chunk.is_empty() || self.max_chars == 0 {
            return;
        }
        let units = chunk.encode_utf16().count();
        if units >= self.max_chars {
            self.reset();
            let mut start = chunk.len();
            for c in chunk.chars().rev() {
                if self.retained + c.len_utf16() > self.max_chars {
                    break;
                }
                start -= c.len_utf8();
                self.retained += c.len_utf16();
            }
            self.active = chunk[start..].to_owned();
            self.active_chars = self.retained;
            return;
        }
        self.active.push_str(chunk);
        self.active_chars += units;
        self.retained += units;
        if self.active_chars >= self.block_size {
            self.sealed.push_back((
                std::mem::take(&mut self.active),
                std::mem::take(&mut self.active_chars),
            ));
        }
        while self.retained > self.max_chars {
            let excess = self.retained - self.max_chars;
            let Some((block, units)) = self.sealed.front_mut() else {
                let (cut, removed) = prefix_units(&self.active, excess);
                self.active.drain(..cut);
                self.active_chars -= removed;
                self.retained -= removed;
                break;
            };
            if *units > excess {
                let (cut, removed) = prefix_units(&block[self.head..], excess);
                self.head += cut;
                *units -= removed;
                self.retained -= removed;
                if *units > 0 {
                    break;
                }
            }
            self.retained -= *units;
            self.sealed.pop_front();
            self.head = 0;
        }
    }

    pub fn reset(&mut self) {
        self.sealed.clear();
        self.head = 0;
        self.retained = 0;
        self.active.clear();
        self.active_chars = 0;
    }

    pub fn segment_count(&self) -> usize {
        self.sealed.len() + usize::from(!self.active.is_empty())
    }
}

fn prefix_units(text: &str, excess: usize) -> (usize, usize) {
    let (mut bytes, mut units) = (0, 0);
    for c in text.chars() {
        bytes += c.len_utf8();
        units += c.len_utf16();
        if units >= excess {
            break;
        }
    }
    (bytes, units)
}

impl std::fmt::Display for ConnectionLogBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut start = self.head;
        for (block, _) in &self.sealed {
            f.write_str(&block[start..])?;
            start = 0;
        }
        f.write_str(&self.active)
    }
}

#[test]
fn connection_log_buffer_counts_utf16_and_keeps_intact_unicode() {
    for block in [1, 3, 128] {
        let mut buffer = ConnectionLogBuffer::new(5, block);
        for text in ["开", "始", "😀", "后", "续"] {
            buffer.append(text);
        }
        assert_eq!(buffer.to_string(), "始😀后续");
        buffer.append("中文");
        assert_eq!(buffer.to_string(), "后续中文");
        buffer.append("abc😀四五六七");
        assert_eq!(buffer.to_string(), "四五六七");
        buffer.reset();
        assert_eq!(buffer.segment_count(), 0);
    }
}

/// Gate terminal inline SSH server-stats polling matching Electron
/// `domain/systemManager/systemTarget.ts:shouldCollectServerStats` (`10e2-125`).
///
/// Rejects network devices (by flag or detected distro), Windows, FreeBSD, unknown
/// targets, and ignores cosmetic `manualDistro` icon overrides by inspecting only
/// `detected_distro` and explicit `os_override`.
pub fn should_collect_terminal_server_stats(
    is_network_device: bool,
    detected_distro: Option<&str>,
    os_override: Option<&str>,
) -> bool {
    use netcatty_domain::host_tree::{
        classify_distro_id, normalize_distro_id, DeviceClass, LINUX_DISTRO_OPTIONS,
    };
    if is_network_device || classify_distro_id(detected_distro) == DeviceClass::NetworkDevice {
        return false;
    }
    if let Some(raw_override) = os_override {
        let norm = raw_override.trim().to_ascii_lowercase();
        if !norm.is_empty() && norm != "auto" {
            return matches!(norm.as_str(), "linux" | "macos" | "darwin");
        }
    }
    let norm = normalize_distro_id(detected_distro);
    if norm.is_empty() {
        return false;
    }
    if norm == "macos" {
        return true;
    }
    if matches!(norm, "windows" | "freebsd") {
        return false;
    }
    LINUX_DISTRO_OPTIONS.contains(&norm)
}

#[test]
fn should_collect_terminal_server_stats_gates_network_windows_freebsd_and_manual_distro() {
    assert!(should_collect_terminal_server_stats(false, Some("ubuntu"), None));
    assert!(should_collect_terminal_server_stats(false, Some("macos"), None));
    assert!(should_collect_terminal_server_stats(false, None, Some("linux")));
    assert!(should_collect_terminal_server_stats(false, None, Some("macos")));
    // Unknown / undetected distro without os_override does not blindly poll (`10e2-125`).
    assert!(!should_collect_terminal_server_stats(false, None, None));
    assert!(!should_collect_terminal_server_stats(false, Some(""), None));
    // Windows, FreeBSD, and explicit os_override=windows/freebsd are excluded.
    assert!(!should_collect_terminal_server_stats(false, Some("windows"), None));
    assert!(!should_collect_terminal_server_stats(false, Some("freebsd"), None));
    assert!(!should_collect_terminal_server_stats(false, Some("ubuntu"), Some("windows")));
    assert!(!should_collect_terminal_server_stats(false, Some("ubuntu"), Some("freebsd")));
    // Network devices are always excluded, even with an os_override.
    assert!(!should_collect_terminal_server_stats(true, Some("ubuntu"), Some("linux")));
    assert!(!should_collect_terminal_server_stats(false, Some("cisco"), None));
    assert!(!should_collect_terminal_server_stats(false, Some("mikrotik"), None));
}

