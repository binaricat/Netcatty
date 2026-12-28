//! Shared interrupt output-gate & password-prefix parsing primitives.
//!
//! 1:1 Rust port of `domain/terminalInterruptParsing.shared.cjs` and
//! `domain/terminalInterruptParsing.shared.d.ts` (`04d4-053`, `04d4-054`).

use regex::Regex;
use std::sync::LazyLock;

const ESC: char = '\x1b';

static ANSI_SEQUENCE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());

static OSC_SEQUENCE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\x1b\].*?(?:\x07|\x1b\\)").unwrap());

static TERMINAL_STATE_RESTORE_SEQUENCE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b[=>]").unwrap());

static PRIVATE_MODE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\x1b\[\?([0-9;:]*)([hl])$").unwrap());

static TRAILING_RESTORE_CONTROL_PREFIX_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\x1b\[\?[0-9;:]*$").unwrap());

static TRAILING_CSI_CONTROL_PREFIX_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\x1b\[[0-?]*[ -/]*$").unwrap());

static PASSWORD_KEYWORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:\bpassword\b|密\s*码|口\s*令)").unwrap());

static TRAILING_COLON_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[:：]\s*$").unwrap());

static SUDO_TAG_ANY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[sudo").unwrap());

static TRAILING_CJK_PASSWORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:密\s*码|口\s*令)\s*$").unwrap());

static INPUT_PASSWORD_EXACT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^input\s+password\s*$").unwrap());

static PASSWORD_EXACT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^password\s*$").unwrap());

static SUDO_TAG_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[sudo[^\]]*\]?\s*").unwrap());

static SUDO_TAG_ONLY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[sudo(?:[^\]]*)\]?\s*$").unwrap());

static PROMPT_BARE_MARKER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[#$>%]\s*$").unwrap());

static PROMPT_NO_SPACE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^ \t\r\n<>]{1,80}[#$>%]\s*$").unwrap());

static PROMPT_GENERAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^\r\n<>]{1,120}[#$>%]\s*$").unwrap());

static PROMPT_ANGLE_WRAP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^<[^>\r\n]{1,80}>\s*$").unwrap());

static PROMPT_BRACKET_WRAP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[[^\]\r\n]{1,120}\]\s*[#$>%]\s*$").unwrap());

const RESTORE_PRIVATE_MODE_PARAMS: &[u32] = &[
    1, 47, 1000, 1002, 1003, 1004, 1005, 1006, 1015, 1047, 1048, 1049, 2004,
];
const SHOW_CURSOR_PRIVATE_MODE_PARAM: u32 = 25;

const PASSWORD_KEYWORD_TARGETS: &[&str] = &[
    "password",
    "password:",
    "password：",
    "密码",
    "密码：",
    "口令",
    "口令：",
    "输入密码",
    "输入密码：",
    "input password",
    "input password:",
];

const PASSWORD_PREFIX_TARGETS: &[&str] = &[
    "password",
    "password:",
    "password：",
    "[sudo",
    "密码",
    "密码：",
    "口令",
    "口令：",
    "输入密码",
    "输入密码：",
    "input password",
    "input password:",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedRestoreControls {
    pub preserved: String,
    pub pending: String,
    pub dropped_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalizedAcceptedText {
    pub data: String,
    pub dropped_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumedCsiCompletion {
    pub text: String,
    pub extra_dropped_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHeldPasswordPrefix {
    pub pending: String,
    pub text: String,
    pub dropped_pending_bytes: usize,
}

pub fn default_measure_length(value: &str) -> usize {
    value.encode_utf16().count()
}

pub fn strip_ansi(value: &str) -> String {
    let without_osc = OSC_SEQUENCE_PATTERN.replace_all(value, "");
    ANSI_SEQUENCE_PATTERN.replace_all(&without_osc, "").into_owned()
}

fn get_private_mode_params(raw: &str) -> Option<(Vec<u32>, char)> {
    let caps = PRIVATE_MODE_PATTERN.captures(raw)?;
    let params_str = caps.get(1)?.as_str();
    let final_ch = caps.get(2)?.as_str().chars().next()?;
    let params: Vec<u32> = params_str
        .split([';', ':'])
        .filter_map(|p| {
            if p.is_empty() {
                Some(0)
            } else {
                p.parse::<u32>().ok()
            }
        })
        .collect();
    if params.is_empty() {
        return None;
    }
    Some((params, final_ch))
}

fn should_preserve_terminal_state_restore(raw: &str) -> bool {
    if raw == "\x1b>" {
        return true;
    }
    let Some((params, final_ch)) = get_private_mode_params(raw) else {
        return false;
    };
    if final_ch == 'h' {
        return params.iter().all(|&p| p == SHOW_CURSOR_PRIVATE_MODE_PARAM);
    }
    params
        .iter()
        .all(|p| RESTORE_PRIVATE_MODE_PARAMS.contains(p))
}

fn get_trailing_restore_control_prefix(text: &str) -> String {
    let Some(escape_index) = text.rfind(ESC) else {
        return String::new();
    };
    let suffix = &text[escape_index..];
    if suffix == "\x1b" {
        return suffix.to_owned();
    }
    if TRAILING_CSI_CONTROL_PREFIX_PATTERN.is_match(suffix) {
        return suffix.to_owned();
    }
    if suffix.starts_with("\x1b[?") && TRAILING_RESTORE_CONTROL_PREFIX_PATTERN.is_match(suffix) {
        return suffix.to_owned();
    }
    String::new()
}

fn get_trailing_osc_control_prefix(text: &str) -> String {
    let Some(osc_index) = text.rfind("\x1b]") else {
        return String::new();
    };
    let suffix = &text[osc_index..];
    if suffix.contains('\x07') || suffix.contains("\x1b\\") {
        return String::new();
    }
    suffix.to_owned()
}

pub fn get_trailing_display_control_prefix(text: &str) -> String {
    let restore = get_trailing_restore_control_prefix(text);
    if !restore.is_empty() {
        return restore;
    }
    get_trailing_osc_control_prefix(text)
}

pub fn extract_terminal_state_restore_controls(
    text: &str,
    hold_trailing_partial: bool,
    measure: Option<&dyn Fn(&str) -> usize>,
) -> ExtractedRestoreControls {
    let measure_fn = |s: &str| measure.map_or_else(|| default_measure_length(s), |f| f(s));
    let pending = if hold_trailing_partial {
        get_trailing_display_control_prefix(text)
    } else {
        String::new()
    };
    let searchable = if pending.is_empty() {
        text
    } else {
        &text[..text.len() - pending.len()]
    };
    let mut preserved = String::new();
    for m in TERMINAL_STATE_RESTORE_SEQUENCE_PATTERN.find_iter(searchable) {
        let raw = m.as_str();
        if should_preserve_terminal_state_restore(raw) {
            preserved.push_str(raw);
        }
    }
    let dropped_bytes = measure_fn(text)
        .saturating_sub(measure_fn(&preserved))
        .saturating_sub(measure_fn(&pending));
    ExtractedRestoreControls {
        preserved,
        pending,
        dropped_bytes,
    }
}

pub fn is_complete_password_prompt(candidate: &str) -> bool {
    let trimmed = candidate.trim_end();
    if trimmed.is_empty() {
        return false;
    }
    PASSWORD_KEYWORD_RE.is_match(trimmed)
        && (TRAILING_COLON_RE.is_match(trimmed)
            || SUDO_TAG_ANY_RE.is_match(trimmed)
            || TRAILING_CJK_PASSWORD_RE.is_match(trimmed)
            || INPUT_PASSWORD_EXACT_RE.is_match(trimmed)
            || PASSWORD_EXACT_RE.is_match(trimmed))
}

pub fn has_trailing_password_keyword_prefix(trimmed: &str) -> bool {
    let lower = trimmed.to_lowercase();
    let lower_chars: Vec<char> = lower.chars().collect();

    for &target in PASSWORD_KEYWORD_TARGETS {
        let target_chars: Vec<char> = target.chars().collect();
        let max_len = lower_chars.len().min(target_chars.len());
        let is_ascii_keyword = target
            .chars()
            .filter(|c| !matches!(c, ':' | '：') && !c.is_whitespace())
            .all(|c| (c as u32) <= 0x7f);
        let min_len = if is_ascii_keyword { 3 } else { 1 };
        if max_len < min_len {
            continue;
        }
        for len in (min_len..=max_len).rev() {
            let suffix = &lower_chars[lower_chars.len() - len..];
            if suffix != &target_chars[..len] {
                continue;
            }
            let before_len = lower_chars.len() - len;
            if before_len == 0 {
                return true;
            }
            let prev = lower_chars[before_len - 1];
            if !prev.is_ascii_alphanumeric() {
                return true;
            }
        }
    }
    false
}

pub fn is_probable_password_prompt_prefix(candidate: &str) -> bool {
    let stripped = strip_ansi(candidate);
    let mut trimmed = stripped.trim_end().to_owned();
    let trailing_control = get_trailing_display_control_prefix(&trimmed);
    if !trailing_control.is_empty() {
        trimmed.truncate(trimmed.len() - trailing_control.len());
        trimmed = trimmed.trim_end().to_owned();
    }
    if trimmed.is_empty() || trimmed.encode_utf16().count() > 160 {
        return false;
    }
    if trimmed.contains('\r') || trimmed.contains('\n') {
        return false;
    }
    if is_complete_password_prompt(&trimmed) {
        return false;
    }

    let lower = trimmed.to_lowercase();
    if PASSWORD_PREFIX_TARGETS
        .iter()
        .any(|target| target.starts_with(&lower))
    {
        return true;
    }

    if let Some(sudo_match) = SUDO_TAG_PREFIX_RE.find(&trimmed) {
        let remainder = &trimmed[sudo_match.end()..];
        if remainder.is_empty() {
            if SUDO_TAG_ONLY_RE.is_match(&trimmed) {
                return true;
            }
        } else {
            let rem_lower = remainder.to_lowercase();
            if PASSWORD_KEYWORD_TARGETS
                .iter()
                .any(|target| target.starts_with(&rem_lower))
            {
                return true;
            }
        }
    }

    has_trailing_password_keyword_prefix(&trimmed)
}

pub fn finalize_accepted_text_after_pending_display_control(
    pending: &str,
    text: &str,
    measure: Option<&dyn Fn(&str) -> usize>,
) -> FinalizedAcceptedText {
    if pending.is_empty() {
        return FinalizedAcceptedText {
            data: text.to_owned(),
            dropped_bytes: 0,
        };
    }
    let measure_fn = |s: &str| measure.map_or_else(|| default_measure_length(s), |f| f(s));
    let combined = format!("{pending}{text}");
    if let Some(m) = TERMINAL_STATE_RESTORE_SEQUENCE_PATTERN.find(&combined) {
        if m.start() == 0 && m.end() > pending.len() {
            let raw = m.as_str();
            let remainder = &combined[m.end()..];
            if should_preserve_terminal_state_restore(raw) {
                return FinalizedAcceptedText {
                    data: format!("{raw}{remainder}"),
                    dropped_bytes: 0,
                };
            }
            return FinalizedAcceptedText {
                data: remainder.to_owned(),
                dropped_bytes: measure_fn(raw),
            };
        }
    }
    if let Some(m) = OSC_SEQUENCE_PATTERN.find(&combined) {
        if m.start() == 0 && m.end() > pending.len() {
            return FinalizedAcceptedText {
                data: combined,
                dropped_bytes: 0,
            };
        }
    }
    if is_probable_password_prompt_prefix(pending) {
        return FinalizedAcceptedText {
            data: combined,
            dropped_bytes: 0,
        };
    }
    FinalizedAcceptedText {
        data: text.to_owned(),
        dropped_bytes: measure_fn(pending),
    }
}

pub fn get_trailing_password_prompt_prefix(text: &str) -> String {
    let trailing = match (text.rfind('\n'), text.rfind('\r')) {
        (Some(a), Some(b)) => &text[a.max(b) + 1..],
        (Some(a), None) => &text[a + 1..],
        (None, Some(b)) => &text[b + 1..],
        (None, None) => text,
    };
    if trailing.is_empty() {
        return String::new();
    }
    if is_probable_password_prompt_prefix(trailing) {
        trailing.to_owned()
    } else {
        String::new()
    }
}

pub fn strip_leading_preserved_overlap(password_pending: &str, preserved: &str) -> String {
    let mut pending = password_pending;
    let mut keep = preserved;
    if pending.is_empty() || keep.is_empty() {
        return pending.to_owned();
    }
    if let Some(rest) = pending.strip_prefix(keep) {
        return rest.to_owned();
    }
    while !pending.is_empty() && !keep.is_empty() {
        let Some(m) = TERMINAL_STATE_RESTORE_SEQUENCE_PATTERN.find(pending) else {
            break;
        };
        if m.start() != 0 {
            break;
        }
        let seq = m.as_str();
        if !should_preserve_terminal_state_restore(seq) || !keep.ends_with(seq) {
            break;
        }
        pending = &pending[seq.len()..];
        keep = &keep[..keep.len() - seq.len()];
    }
    pending.to_owned()
}

pub fn consume_trailing_csi_completion(pending: &str, text: &str) -> ConsumedCsiCompletion {
    let control = get_trailing_display_control_prefix(pending);
    if control.is_empty() || !control.starts_with("\x1b[") {
        return ConsumedCsiCompletion {
            text: text.to_owned(),
            extra_dropped_bytes: 0,
        };
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let code = bytes[i];
        if (0x30..=0x3f).contains(&code) || (0x20..=0x2f).contains(&code) {
            i += 1;
            continue;
        }
        if (0x40..=0x7e).contains(&code) {
            return ConsumedCsiCompletion {
                text: text[i + 1..].to_owned(),
                extra_dropped_bytes: i + 1,
            };
        }
        break;
    }
    ConsumedCsiCompletion {
        text: text.to_owned(),
        extra_dropped_bytes: 0,
    }
}

pub fn is_standalone_holdable_control_prefix(pending: &str) -> bool {
    if pending.is_empty() {
        return false;
    }
    if pending == "\x1b" || pending == "\x1b[" {
        return true;
    }
    if pending.starts_with("\x1b[?") && TRAILING_RESTORE_CONTROL_PREFIX_PATTERN.is_match(pending) {
        return true;
    }
    pending.starts_with("\x1b]")
}

pub fn extract_drain_hold(
    text: &str,
    hold_trailing_partial: bool,
    measure: Option<&dyn Fn(&str) -> usize>,
) -> ExtractedRestoreControls {
    let measure_fn = |s: &str| measure.map_or_else(|| default_measure_length(s), |f| f(s));
    let restore_controls =
        extract_terminal_state_restore_controls(text, hold_trailing_partial, measure);
    if !hold_trailing_partial {
        return restore_controls;
    }

    let control_pending = restore_controls.pending.clone();
    let text_without_control = if control_pending.is_empty() {
        text
    } else {
        &text[..text.len() - control_pending.len()]
    };
    let password_pending = strip_leading_preserved_overlap(
        &get_trailing_password_prompt_prefix(text_without_control),
        &restore_controls.preserved,
    );
    if password_pending.is_empty() || !is_probable_password_prompt_prefix(&password_pending) {
        if !control_pending.is_empty() && !is_standalone_holdable_control_prefix(&control_pending) {
            return ExtractedRestoreControls {
                dropped_bytes: measure_fn(text)
                    .saturating_sub(measure_fn(&restore_controls.preserved)),
                preserved: restore_controls.preserved,
                pending: String::new(),
            };
        }
        return restore_controls;
    }

    let pending = format!("{password_pending}{control_pending}");
    let dropped_bytes = measure_fn(text)
        .saturating_sub(measure_fn(&restore_controls.preserved))
        .saturating_sub(measure_fn(&pending));
    ExtractedRestoreControls {
        preserved: restore_controls.preserved,
        pending,
        dropped_bytes,
    }
}

pub fn is_password_prefix_pending(pending: &str) -> bool {
    !pending.is_empty() && is_probable_password_prompt_prefix(pending)
}

pub fn get_last_visible_line(text: &str) -> String {
    let normalized = strip_ansi(text).replace('\r', "\n");
    let last_line = match normalized.rfind('\n') {
        Some(idx) => &normalized[idx + 1..],
        None => &normalized,
    };
    last_line.trim_end().to_owned()
}

pub fn resolve_held_password_prefix(
    pending: &str,
    text: &str,
    measure: Option<&dyn Fn(&str) -> usize>,
) -> ResolvedHeldPasswordPrefix {
    if !is_password_prefix_pending(pending) {
        return ResolvedHeldPasswordPrefix {
            pending: pending.to_owned(),
            text: text.to_owned(),
            dropped_pending_bytes: 0,
        };
    }
    let measure_fn = |s: &str| measure.map_or_else(|| default_measure_length(s), |f| f(s));
    if text.starts_with('\r') || text.starts_with('\n') {
        return ResolvedHeldPasswordPrefix {
            pending: String::new(),
            text: text.to_owned(),
            dropped_pending_bytes: measure_fn(pending),
        };
    }
    let combined = format!("{pending}{text}");
    let last_line = get_last_visible_line(&combined);
    if is_complete_password_prompt(&last_line) || is_probable_password_prompt_prefix(&last_line) {
        return ResolvedHeldPasswordPrefix {
            pending: String::new(),
            text: combined,
            dropped_pending_bytes: 0,
        };
    }
    let consumed = consume_trailing_csi_completion(pending, text);
    ResolvedHeldPasswordPrefix {
        pending: String::new(),
        text: consumed.text,
        dropped_pending_bytes: measure_fn(pending) + consumed.extra_dropped_bytes,
    }
}

pub fn get_prompt_candidate_suffix(text: &str) -> Option<String> {
    let normalized = strip_ansi(text).replace('\r', "\n");
    let candidate = match normalized.rfind('\n') {
        Some(idx) => &normalized[idx + 1..],
        None => &normalized,
    }
    .trim_end();
    if candidate.is_empty() || candidate.encode_utf16().count() > 160 {
        return None;
    }

    let looks_like_prompt = is_complete_password_prompt(candidate)
        || PROMPT_BARE_MARKER_RE.is_match(candidate)
        || PROMPT_NO_SPACE_RE.is_match(candidate)
        || PROMPT_GENERAL_RE.is_match(candidate)
        || PROMPT_ANGLE_WRAP_RE.is_match(candidate)
        || PROMPT_BRACKET_WRAP_RE.is_match(candidate);
    if !looks_like_prompt {
        return None;
    }

    let suffix = match (text.rfind('\n'), text.rfind('\r')) {
        (Some(a), Some(b)) => &text[a.max(b) + 1..],
        (Some(a), None) => &text[a + 1..],
        (None, Some(b)) => &text[b + 1..],
        (None, None) => text,
    };
    Some(suffix.to_owned())
}

/// Returns `true` for protocols where an urgent Ctrl+C interrupt arms the
/// stale-output display drain gate (`terminalOutputPipeline.ts:155-160`).
pub fn should_arm_terminal_interrupt_display_gate_for_protocol(protocol: &str) -> bool {
    protocol.is_empty() || protocol.eq_ignore_ascii_case("ssh")
}

#[derive(Debug, Default, Clone, Copy)]
enum EchoState {
    #[default]
    Ground,
    Caret,
    Escape,
    Osc,
    ControlString,
}

/// Stateful interrupt stale-output display gate driven by `TerminalEngine`
/// after an urgent SSH `Ctrl+C` (`04d4-053`, `04d4-054`).
#[derive(Debug, Default)]
pub struct InterruptDisplayGate {
    armed_at: Option<std::time::Instant>,
    last_chunk_at: Option<std::time::Instant>,
    pending_display_control: String,
    dropped_bytes: usize,
    saw_dropped_newline: bool,
    echo_state: EchoState,
}

impl InterruptDisplayGate {
    const QUIET_GAP_MS: u64 = 120;
    const MAX_DRAIN_MS: u64 = 1200;

    pub fn arm(&mut self) {
        self.reset();
        self.armed_at = Some(std::time::Instant::now());
    }

    pub fn reset(&mut self) {
        self.armed_at = None;
        self.last_chunk_at = None;
        self.pending_display_control.clear();
        self.dropped_bytes = 0;
        self.saw_dropped_newline = false;
        self.echo_state = EchoState::Ground;
    }

    pub fn is_armed(&self) -> bool {
        self.armed_at.is_some()
    }

    pub fn dropped_bytes(&self) -> usize {
        self.dropped_bytes
    }

    /// Filter an incoming chunk while the interrupt display gate is armed.
    /// Returns `Some(filtered_text)` if text should be delivered to the VT
    /// parser, or `None` if the entire chunk was absorbed as stale flood.
    pub fn filter_chunk(&mut self, text: &str) -> Option<String> {
        let armed_at = self.armed_at?;
        let now = std::time::Instant::now();
        let elapsed_total = now.saturating_duration_since(armed_at).as_millis() as u64;
        let quiet_elapsed = self
            .last_chunk_at
            .map(|t| now.saturating_duration_since(t).as_millis() as u64)
            .unwrap_or(0);
        self.last_chunk_at = Some(now);

        if elapsed_total >= Self::MAX_DRAIN_MS || quiet_elapsed >= Self::QUIET_GAP_MS {
            let pending = std::mem::take(&mut self.pending_display_control);
            self.armed_at = None;
            let finalized =
                finalize_accepted_text_after_pending_display_control(&pending, text, None);
            self.dropped_bytes = self.dropped_bytes.saturating_add(finalized.dropped_bytes);
            return (!finalized.data.is_empty()).then_some(finalized.data);
        }

        let pending = std::mem::take(&mut self.pending_display_control);
        // Scan each incoming byte once, never replaying held OSC bytes. ESC
        // ends a control string and starts the next escape (including ST).
        use EchoState::*;
        for (i, byte) in text.bytes().enumerate() {
            self.echo_state = match (self.echo_state, byte) {
                (_, 0x1b) => Escape,
                (_, 0x18 | 0x1a) | (Osc, 0x07) => Ground,
                (Escape, b']') => Osc,
                (Escape, b'P' | b'X' | b'^' | b'_') => ControlString,
                (Osc | ControlString, _) => self.echo_state,
                (_, b'^') => Caret,
                (Caret, b'C') => {
                    // The caret may have ended the previous chunk.
                    let before = format!("{pending}{}", &text[..i.saturating_sub(1)]);
                    let restore = extract_terminal_state_restore_controls(&before, false, None);
                    self.dropped_bytes = self.dropped_bytes.saturating_add(restore.dropped_bytes);
                    self.armed_at = None;
                    return Some(format!("{}^{}", restore.preserved, &text[i..]));
                }
                _ => Ground,
            };
        }

        let resolved = resolve_held_password_prefix(&pending, text, None);
        self.dropped_bytes = self
            .dropped_bytes
            .saturating_add(resolved.dropped_pending_bytes);
        let combined = format!("{}{}", resolved.pending, resolved.text);

        // A partial title can also end in a shell prompt marker.
        let prompt = match self.echo_state {
            Osc | ControlString => None,
            _ => get_prompt_candidate_suffix(&combined),
        };
        if let Some(prompt_suffix) = prompt {
            self.armed_at = None;
            let before_prompt = &combined[..combined.len().saturating_sub(prompt_suffix.len())];
            let restore = extract_terminal_state_restore_controls(before_prompt, false, None);
            self.dropped_bytes = self.dropped_bytes.saturating_add(restore.dropped_bytes);
            let newline = if self.saw_dropped_newline || before_prompt.contains(['\r', '\n']) {
                "\r\n"
            } else {
                ""
            };
            self.saw_dropped_newline = false;
            return Some(format!("{}{}{}", restore.preserved, newline, prompt_suffix));
        }

        let hold = extract_drain_hold(&combined, true, None);
        if combined.contains(['\r', '\n']) {
            self.saw_dropped_newline = true;
        }
        self.pending_display_control = hold.pending;
        self.dropped_bytes = self.dropped_bytes.saturating_add(hold.dropped_bytes);
        (!hold.preserved.is_empty()).then_some(hold.preserved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_and_restore_controls_preserve_only_safe_sequences() {
        assert_eq!(strip_ansi("\x1b[31mhello\x1b[0m\x1b]0;title\x07!"), "hello!");
        let extracted = extract_terminal_state_restore_controls(
            "flood\x1b[?1049l\x1b[31mred\x1b[?25h\x1b>\x1b[?100",
            true,
            None,
        );
        assert_eq!(extracted.preserved, "\x1b[?1049l\x1b[?25h\x1b>");
        assert_eq!(extracted.pending, "\x1b[?100");
        assert!(extracted.dropped_bytes > 0);

        let finalized =
            finalize_accepted_text_after_pending_display_control("\x1b[?100", "0l$ ", None);
        assert_eq!(finalized.data, "\x1b[?1000l$ ");
        assert_eq!(finalized.dropped_bytes, 0);

        let finalized_sgr =
            finalize_accepted_text_after_pending_display_control("\x1b[31", "m$ ", None);
        assert_eq!(finalized_sgr.data, "$ ");
        assert_eq!(finalized_sgr.dropped_bytes, 5);
    }

    #[test]
    fn password_prompt_prefix_and_drain_hold_handle_split_styled_and_cjk_chunks() {
        assert!(is_complete_password_prompt("[sudo] password for alice: "));
        assert!(is_complete_password_prompt("用户 的密码"));
        assert!(!is_complete_password_prompt("Password authentication failed"));

        assert!(is_probable_password_prompt_prefix("Pass"));
        assert!(is_probable_password_prompt_prefix("\x1b[31mPass\x1b["));
        assert!(is_probable_password_prompt_prefix("alice@host's pass"));
        assert!(is_probable_password_prompt_prefix("用户 的密"));
        assert!(is_probable_password_prompt_prefix("[sudo] pass"));
        assert!(is_probable_password_prompt_prefix("pa"));
        assert!(!is_probable_password_prompt_prefix("alice@host's pa"));
        assert!(is_probable_password_prompt_prefix("alice@host's pas"));

        // Styled split mid-CSI: "\x1b[31mPass\x1b[" + "0mword: "
        let held = extract_drain_hold("stale\n\x1b[?1049l\x1b[31mPass\x1b[", true, None);
        assert_eq!(held.preserved, "\x1b[?1049l");
        assert_eq!(held.pending, "\x1b[31mPass\x1b[");
        assert!(is_password_prefix_pending(&held.pending));

        let completed = resolve_held_password_prefix(&held.pending, "0mword: ", None);
        assert_eq!(completed.pending, "");
        assert_eq!(completed.text, "\x1b[31mPass\x1b[0mword: ");
        assert_eq!(completed.dropped_pending_bytes, 0);

        // False positive held prefix ending mid-CSI discards completion bytes too ("Pass\x1b[0" + "m$ ")
        let discarded = resolve_held_password_prefix("Pass\x1b[0", "m$ ", None);
        assert_eq!(discarded.pending, "");
        assert_eq!(discarded.text, "$ ");
        assert_eq!(discarded.dropped_pending_bytes, 8);

        // Standalone incomplete SGR CSI (ESC[31) must NOT be held alone
        assert!(!is_standalone_holdable_control_prefix("\x1b[31"));
        assert!(is_standalone_holdable_control_prefix("\x1b[?1049"));
        assert!(is_standalone_holdable_control_prefix("\x1b]0;title"));
        let drop_sgr = extract_drain_hold("noise\x1b[31", true, None);
        assert_eq!(drop_sgr.pending, "");
    }

    #[test]
    fn strip_overlap_and_prompt_candidate_suffix_match_official_rules() {
        assert_eq!(
            strip_leading_preserved_overlap("\x1b[?1049lPass", "\x1b[?25h\x1b[?1049l"),
            "Pass"
        );
        assert_eq!(
            strip_leading_preserved_overlap("login pass", "\x1b[?1049l"),
            "login pass"
        );
        assert_eq!(
            get_prompt_candidate_suffix("output\r\n[sudo] password for root: ").as_deref(),
            Some("[sudo] password for root: ")
        );
        assert_eq!(
            get_prompt_candidate_suffix("output\nuser@host:~$ ").as_deref(),
            Some("user@host:~$ ")
        );
        assert_eq!(get_prompt_candidate_suffix("plain log line"), None);
    }

    #[test]
    fn interrupt_gate_preserves_dropped_newline_before_split_prompt() {
        for dropped in ["\r\n", "stale flood\r\n"] {
            let mut gate = InterruptDisplayGate::default();
            gate.arm();
            assert_eq!(gate.filter_chunk(dropped), None);
            assert_eq!(
                gate.filter_chunk("user@host:~$ ").as_deref(),
                Some("\r\nuser@host:~$ ")
            );
            assert!(!gate.is_armed());
            assert!(!gate.saw_dropped_newline);
        }
    }

    #[test]
    fn interrupt_gate_separates_repeated_idle_prompts_after_split_caret_echo() {
        let mut gate = InterruptDisplayGate::default();
        let mut displayed = String::from("user@host:~$ ");
        for _ in 0..3 {
            gate.arm();
            displayed.push_str(&gate.filter_chunk("^C\r\n").unwrap());
            assert!(!gate.is_armed());
            // Once disarmed, the engine passes subsequent chunks through.
            displayed.push_str("user@host:~$ ");
        }
        assert_eq!(
            displayed,
            "user@host:~$ ^C\r\nuser@host:~$ ^C\r\nuser@host:~$ ^C\r\nuser@host:~$ "
        );
    }

    #[test]
    fn interrupt_gate_releases_display_on_caret_echo_with_custom_prompt() {
        // The PTY echoes `^C` before emitting the shell prompt. Its presence
        // must end the stale-output drain even when the prompt does not match
        // the light prompt heuristics (e.g. Starship/Powerlevel10k glyphs).
        let mut gate = InterruptDisplayGate::default();
        gate.arm();
        let accepted = gate.filter_chunk("stale flood line\r\n^C\r\n\x1b[32m❯\x1b[0m ~ ");
        assert_eq!(
            accepted.as_deref(),
            Some("^C\r\n\x1b[32m❯\x1b[0m ~ ")
        );
        assert!(!gate.is_armed());
        assert!(gate.dropped_bytes() > 0);
    }

    #[test]
    fn interrupt_gate_ignores_caret_echo_inside_control_strings() {
        for control in ["\x1b]0;grep '^C' log\x07", "\x1b]2;^C$\x1b\\", "\x1bPq^C\x1b\\"] {
            for split in 0..=control.len() {
                let mut gate = InterruptDisplayGate::default();
                gate.arm();
                let (first, second) = control.split_at(split);
                assert_eq!(gate.filter_chunk(first), None);
                assert_eq!(gate.filter_chunk(second), None);
                assert!(gate.is_armed());
                assert_eq!(gate.filter_chunk("stale\r\n^"), None);
                assert_eq!(gate.filter_chunk("C\r\n❯ ~ ").as_deref(), Some("^C\r\n❯ ~ "));
            }
            let mut gate = InterruptDisplayGate::default();
            gate.arm();
            let accepted = gate.filter_chunk(&format!("{control}stale^C\r\n❯ ~ "));
            assert_eq!(accepted.as_deref(), Some("^C\r\n❯ ~ "));
        }
    }

    #[test]
    fn interrupt_gate_releases_display_when_caret_echo_is_split_across_chunks() {
        let mut gate = InterruptDisplayGate::default();
        gate.arm();
        assert_eq!(gate.filter_chunk("stale flood line\r\n^"), None);
        let accepted = gate.filter_chunk("C\r\n➜  ~ ");
        assert_eq!(accepted.as_deref(), Some("^C\r\n➜  ~ "));
        assert!(!gate.is_armed());
    }
}
