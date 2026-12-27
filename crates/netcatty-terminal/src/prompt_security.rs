//! Terminal prompt security classification, streaming output folding,
//! JumpServer menu detection, prompt hostname extraction, and autocomplete
//! sensitive-prompt / plugin-provider gating.
//!
//! 1:1 Rust port of:
//! - `domain/terminalPromptSecurity.shared.cjs`
//! - `domain/terminalPromptSecurity.ts` (`04d4-072`–`04d4-076`)
//! - `components/terminal/autocomplete/terminalAutocompletePrompt.ts` (`04e-147`)
//! - `components/terminal/TerminalAutocomplete.tsx:109-117` (`04e-003`)

use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

pub const MAX_PROMPT_SECURITY_TAIL_CHARS: usize = 2_048;

static ANSI_CONTROL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());

static OSC_CONTROL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\x1b\][^\x07]*?(?:\x07|\x1b\\)").unwrap());

static CURSOR_POSITION_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[\d*(?:;(\d*))?[Hf]").unwrap());

static PROMPT_MARKER_LINE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[#$%]$").unwrap());

static BRACKETED_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:\([^()\r\n]+\)\s+)?\[([^\s@\]]+)@([^\s\]:#$%]+)(?:\s+[^\]\r\n]+)?\](?:[$#%]|\s+[A-Za-z][A-Za-z0-9_.-]{0,31}\s*=\s*(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d))?$",
    )
    .unwrap()
});

static SPACED_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\s+([^\s@]+)\s+@\s+([^\s\]]+)").unwrap());

static POSIX_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\([^()\r\n]+\)\s+)?([^\s@():\]]+)@([^\s\]:#$%]+)(?::[^\r\n#$%]*)?[$#%]?$")
        .unwrap()
});

static ZSH_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\([^()\r\n]+\)\s+)?([^\s@]+)@([^\s:%#$]+)\s+[^\s%#$][^%#$\r\n]*\s+[#$%]$")
        .unwrap()
});

static ALPINE_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z0-9_][A-Za-z0-9_.-]*):(?:~(?:/[^#$>\\\r\n]*)?|/[^#$>\\\r\n]*)[#$]?$")
        .unwrap()
});

static MACOS_ROOT_PROMPT_IDENTITY_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z0-9_][A-Za-z0-9_.-]*):(?:~|/[^#$>\\\s]*)\s+[A-Za-z0-9_.-]+[#$]?$")
        .unwrap()
});

static JUMP_SERVER_MENU_PROMPT_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:Opt|\[Host\])>$").unwrap());

static JUMP_SERVER_MENU_LINE_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:Opt|\[Host\])>(?:\s+\S.*)?$").unwrap());

static PROMPT_HOST_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\[[A-Fa-f0-9:.]+\]|[A-Za-z0-9_][A-Za-z0-9_.-]*)$").unwrap());

static SENSITIVE_LABEL_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:",
        r"pass(?:word|phrase|code)|",
        r"one[\s-]?time(?:\s+(?:password|passcode|code|token))?|",
        r"\botp\b|",
        r"verification(?:\s+(?:code|token|passcode))?|",
        r"authentication\s+(?:code|token|passcode)|",
        r"security\s+(?:code|token|passcode|pin)|",
        r"\bpin\b|",
        r"\btoken\b|",
        r"2fa|",
        r"two[\s-]?factor|",
        r"multi[\s-]?factor|",
        r"\bmfa\b|",
        r"second\s+factor|",
        r"secondary(?:\s+\w+){0,3}\s+passw(?:ord)?|",
        r"second(?:\s+\w+){0,3}\s+passw(?:ord)?|",
        r"additional(?:\s+\w+){0,3}\s+passw(?:ord)?|",
        r"re[-\s]?enter\s+passw(?:ord)?|",
        r"confirm\s+passw(?:ord)?|",
        r"\bedr\b|",
        r"\bduo\b|",
        r"密码|口令|动态|一次性|验证码|验证信息|令牌|双因素|多因素|短信验证|手机验证|二次|安全密码|挑战码",
        r")"
    ))
    .unwrap()
});

static SENSITIVE_PREFIX_REQUEST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|\s)(?:enter|input|provide|type|scan|please|your|current|new|old)\s*$|(?:输入|请输入|请)\s*$").unwrap()
});

static SENSITIVE_SUFFIX_FOR_OF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s+(?:for|of)\s+[^\r\n]{1,96}$").unwrap());

static SENSITIVE_SUFFIX_DELIM_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[^\r\n:：>›»]{0,96}[:：>›»]\s*[^\r\n]{0,1024}$").unwrap());

static WIN_PATH_PROMPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:PS\s+)?[A-Za-z]:[\\/].*>$").unwrap());

static PATH_OR_AT_GT_PROMPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[@\\/~:]\S*>$").unwrap());

static HOST_STYLE_GT_PROMPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+(?:\([^)]{1,128}\))?>$").unwrap());

static SHELL_NAME_BODY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:bash|zsh|sh|fish|ksh|csh|tcsh|dash)(?:-[\d.]+)?$").unwrap()
});

static SIMPLE_LOWER_BODY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9_.-]+$").unwrap());

static UNTRUSTED_INPUT_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\b(?:secret|passphrase|password|passcode|token|key|pin|otp)\b|密码|口令|令牌|密钥|验证码)").unwrap()
});

static LEAD_EN_PROMPT_VERB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:please\s+)?(?:enter|input|type)\s+(?:your\s+)?").unwrap());

static LEAD_YOUR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^your\s+").unwrap());

static LEAD_ZH_PROMPT_VERB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:请输入|请|输入)").unwrap());

static WHITESPACE_COLLAPSE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

static TRUSTED_ORDINARY_INPUT_LABELS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "email",
        "e-mail",
        "email address",
        "e-mail address",
        "username",
        "user name",
        "user",
        "userid",
        "user id",
        "login",
        "login name",
        "name",
        "full name",
        "account",
        "account name",
        "邮箱",
        "电子邮箱",
        "电子邮件",
        "用户名",
        "用户",
        "姓名",
        "账号",
        "帐户",
        "账户",
        "登录名",
    ]
    .into_iter()
    .collect()
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConfirmedPromptOptions {
    pub allow_host_style_greater_than: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UntrustedPromptOptions {
    pub allow_host_style_greater_than: bool,
    pub alternate_screen: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SensitiveLatchSource {
    #[default]
    Heuristic,
    Explicit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptSecurityFoldState {
    pub origin: String,
    pub current: String,
    pub prompt_text: String,
    pub pending_cr: bool,
    /// A sensitive challenge ended in this chunk, not a persistent latch.
    pub completed_challenge: bool,
}

fn take_last_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_owned();
    }
    let skip = total - max_chars;
    s.chars().skip(skip).collect()
}

fn take_first_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

pub fn strip_terminal_control_sequences(value: &str) -> String {
    let without_osc = OSC_CONTROL_PATTERN.replace_all(value, "");
    ANSI_CONTROL_PATTERN.replace_all(&without_osc, "").into_owned()
}

pub fn split_terminal_logical_lines(value: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let bytes = value.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch != b'\n' && ch != b'\r' {
            i += 1;
            continue;
        }
        lines.push(&value[start..i]);
        if ch == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            i += 1;
        }
        start = i + 1;
        i += 1;
    }
    lines.push(&value[start..]);
    lines
}

pub fn is_bash_ps2_continuation_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed == ">" || trimmed.starts_with("> ")
}

fn last_logical_line(value: &str) -> String {
    let plain = strip_terminal_control_sequences(value);
    let tail = match (plain.rfind('\n'), plain.rfind('\r')) {
        (Some(a), Some(b)) => &plain[a.max(b) + 1..],
        (Some(a), None) => &plain[a + 1..],
        (None, Some(b)) => &plain[b + 1..],
        (None, None) => &plain,
    };
    take_last_chars(tail, MAX_PROMPT_SECURITY_TAIL_CHARS)
}

/// Keep enough raw output to recognize authentication prompts split across
/// transport chunks without retaining terminal history or unbounded data.
pub fn append_terminal_prompt_security_tail(previous: &str, chunk: &str) -> String {
    append_terminal_prompt_security_tail_with_limit(previous, chunk, MAX_PROMPT_SECURITY_TAIL_CHARS)
}

pub fn append_terminal_prompt_security_tail_with_limit(
    previous: &str,
    chunk: &str,
    max_chars: usize,
) -> String {
    let combined = format!("{previous}{chunk}");
    let tail = match (combined.rfind('\n'), combined.rfind('\r')) {
        (Some(a), Some(b)) => &combined[a.max(b) + 1..],
        (Some(a), None) => &combined[a + 1..],
        (None, Some(b)) => &combined[b + 1..],
        (None, None) => &combined,
    };
    take_last_chars(tail, max_chars)
}

fn next_heredoc_prompt_origin(origin: &str, completed_line: &str) -> String {
    let plain = strip_terminal_control_sequences(completed_line);
    let trimmed = plain.trim();
    if is_bash_ps2_continuation_line(trimmed) {
        return origin.to_owned();
    }
    take_first_chars(trimmed, MAX_PROMPT_SECURITY_TAIL_CHARS)
}

/// Fold an incoming transport chunk into the rolling prompt-security state.
///
/// Tracks CUP/HVP column-1 cursor-positioning redraws (`#4107`) and bash PS2
/// heredoc opener lines (`#3796`) across arbitrary chunk boundaries.
pub fn fold_terminal_prompt_security_output(
    state: &PromptSecurityFoldState,
    chunk: &str,
) -> PromptSecurityFoldState {
    let mut pending_cr = state.pending_cr;
    let mut input = chunk;
    if pending_cr && input.starts_with('\n') {
        input = &input[1..];
        pending_cr = false;
    }
    let raw_combined = format!("{}{}", state.current, input);
    let combined = CURSOR_POSITION_PATTERN
        .replace_all(&raw_combined, |caps: &regex::Captures| {
            let col = caps
                .get(1)
                .map(|m| m.as_str())
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            if col <= 1 {
                "\r".to_owned()
            } else {
                caps[0].to_owned()
            }
        })
        .into_owned();

    let mut origin = state.origin.clone();
    let lines = split_terminal_logical_lines(&combined);
    let mut completed_challenge = false;
    if lines.len() > 1 {
        for line in &lines[..lines.len() - 1] {
            completed_challenge = completed_challenge || is_sensitive_terminal_challenge(line);
            origin = next_heredoc_prompt_origin(&origin, line);
        }
    }
    let current = append_terminal_prompt_security_tail("", &combined);
    let plain = strip_terminal_control_sequences(&current);
    let prompt_text = if plain.trim() == ">" && !origin.is_empty() {
        format!("{origin}\n{plain}")
    } else {
        plain
    };
    if input.ends_with('\r') {
        pending_cr = true;
    } else if !input.is_empty() {
        pending_cr = false;
    }
    PromptSecurityFoldState {
        origin,
        current,
        prompt_text,
        pending_cr,
        completed_challenge,
    }
}

pub fn is_sensitive_terminal_challenge(value: &str) -> bool {
    let line = last_logical_line(value);
    let line = line.trim();
    if line.is_empty() {
        return false;
    }
    let Some(label) = SENSITIVE_LABEL_PATTERN.find(line) else {
        return false;
    };
    let prefix = line[..label.start()].trim();
    let suffix = &line[label.end()..];
    if suffix.trim().is_empty() {
        return prefix.is_empty() || SENSITIVE_PREFIX_REQUEST_RE.is_match(prefix);
    }
    if SENSITIVE_SUFFIX_FOR_OF_RE.is_match(suffix) {
        return true;
    }
    SENSITIVE_SUFFIX_DELIM_RE.is_match(suffix)
}

fn is_plausible_shell_prompt_body(body: &str) -> bool {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.contains(['@', '/', '\\', '~', ':']) {
        return true;
    }
    if SHELL_NAME_BODY_RE.is_match(trimmed) {
        return true;
    }
    SIMPLE_LOWER_BODY_RE.is_match(trimmed)
}

fn command_after_confirmed_shell_prompt(
    line: &str,
    options: ConfirmedPromptOptions,
) -> Option<&str> {
    let text = line.trim();
    for (i, ch) in text.char_indices() {
        if !matches!(ch, '$' | '#' | '%' | '>') {
            continue;
        }
        let next_idx = i + ch.len_utf8();
        if next_idx >= text.len() {
            continue;
        }
        let rest = &text[next_idx..];
        let mut rest_chars = rest.chars();
        if !rest_chars.next().is_some_and(char::is_whitespace) || rest.trim().is_empty() {
            continue;
        }
        let candidate = &text[..next_idx];
        if !is_confirmed_terminal_shell_prompt(candidate, options) {
            continue;
        }
        if matches!(ch, '$' | '#' | '%') && !is_plausible_shell_prompt_body(&text[..i]) {
            continue;
        }
        return Some(rest);
    }
    None
}

fn is_heredoc_ps2_continuation(value: &str, options: ConfirmedPromptOptions) -> bool {
    let stripped = strip_terminal_control_sequences(value);
    let lines = split_terminal_logical_lines(&stripped);
    if lines.len() < 2 {
        return false;
    }
    let mut index = lines.len() as isize - 2;
    while index >= 0 && is_bash_ps2_continuation_line(lines[index as usize]) {
        index -= 1;
    }
    if index < 0 {
        return false;
    }
    command_after_confirmed_shell_prompt(lines[index as usize], options)
        .is_some_and(|cmd| cmd.contains("<<"))
}

pub fn is_confirmed_terminal_shell_prompt(
    prompt_text: &str,
    options: ConfirmedPromptOptions,
) -> bool {
    let prompt = last_logical_line(prompt_text);
    let prompt = prompt.trim();
    if prompt.is_empty() || is_sensitive_terminal_challenge(prompt) {
        return false;
    }
    if prompt
        .chars()
        .any(|c| matches!(c, '❯' | '❮' | '→' | '➜' | '➤' | '⟩' | '»' | '›'))
    {
        return true;
    }
    if prompt
        .chars()
        .any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
    {
        return true;
    }
    if prompt.ends_with(['$', '#', '%']) {
        return true;
    }
    if prompt == ">" {
        return is_heredoc_ps2_continuation(prompt_text, options);
    }
    if !prompt.ends_with('>') {
        return false;
    }
    if WIN_PATH_PROMPT_RE.is_match(prompt) {
        return true;
    }
    if PATH_OR_AT_GT_PROMPT_RE.is_match(prompt) {
        return true;
    }
    options.allow_host_style_greater_than && HOST_STYLE_GT_PROMPT_RE.is_match(prompt)
}

pub fn is_jump_server_menu_prompt(value: &str) -> bool {
    let line = last_logical_line(value);
    let line = line.trim();
    !line.is_empty() && JUMP_SERVER_MENU_PROMPT_PATTERN.is_match(line)
}

pub fn is_jump_server_menu_line(value: &str) -> bool {
    let line = last_logical_line(value);
    let line = line.trim();
    !line.is_empty() && JUMP_SERVER_MENU_LINE_PATTERN.is_match(line)
}

fn prompt_hostname_from_line(line: &str) -> Option<String> {
    let patterns: [(&Regex, usize); 6] = [
        (&BRACKETED_PROMPT_IDENTITY_PATTERN, 2),
        (&SPACED_PROMPT_IDENTITY_PATTERN, 2),
        (&POSIX_PROMPT_IDENTITY_PATTERN, 2),
        (&ZSH_PROMPT_IDENTITY_PATTERN, 2),
        (&MACOS_ROOT_PROMPT_IDENTITY_PATTERN, 1),
        (&ALPINE_PROMPT_IDENTITY_PATTERN, 1),
    ];
    for (pattern, group) in patterns {
        let Some(caps) = pattern.captures(line) else {
            continue;
        };
        let Some(m) = caps.get(group) else {
            continue;
        };
        let hostname = m.as_str().trim_end_matches(['.', ',', ';']);
        if PROMPT_HOST_PATTERN.is_match(hostname) {
            return Some(hostname.to_owned());
        }
    }
    None
}

pub fn extract_terminal_prompt_hostname(value: &str) -> Option<String> {
    let plain = strip_terminal_control_sequences(value);
    if plain.is_empty() || is_sensitive_terminal_challenge(&plain) {
        return None;
    }
    let lines = split_terminal_logical_lines(&plain);
    let last_line_index = lines.len().checked_sub(1)?;
    let mut marker_index = last_line_index as isize;
    while marker_index >= 0 && lines[marker_index as usize].trim().is_empty() {
        marker_index -= 1;
    }
    if marker_index < 0 {
        return None;
    }
    let marker_index = marker_index as usize;
    let has_trailing_line_breaks = marker_index < last_line_index;
    let marker_line = lines[marker_index].trim();
    if !PROMPT_MARKER_LINE_PATTERN.is_match(marker_line) {
        if has_trailing_line_breaks {
            return None;
        }
        return if marker_line.ends_with(['#', '$', '%']) {
            prompt_hostname_from_line(marker_line)
        } else {
            None
        };
    }

    let mut identity_index = marker_index as isize - 1;
    while identity_index >= 0 {
        let trimmed = lines[identity_index as usize].trim();
        if trimmed.is_empty() || trimmed == marker_line {
            identity_index -= 1;
        } else {
            break;
        }
    }
    if identity_index < 0 {
        return None;
    }
    let identity_line = lines[identity_index as usize].trim();
    if is_sensitive_terminal_challenge(identity_line) {
        return None;
    }
    prompt_hostname_from_line(identity_line)
}

fn has_typed_input_after_confirmed_prompt(line: &str, options: ConfirmedPromptOptions) -> bool {
    command_after_confirmed_shell_prompt(line, options).is_some()
}

pub fn is_untrusted_terminal_input_prompt(value: &str, options: UntrustedPromptOptions) -> bool {
    let prompt = last_logical_line(value);
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return false;
    }
    if is_sensitive_terminal_challenge(prompt) {
        return true;
    }
    // Vim command-mode entry on the alternate screen (#3422).
    if options.alternate_screen && prompt == ":" {
        return false;
    }
    if !prompt.ends_with([':', '：', '>', '›', '»']) {
        return false;
    }
    let confirmed_opts = ConfirmedPromptOptions {
        allow_host_style_greater_than: options.allow_host_style_greater_than,
    };
    if has_typed_input_after_confirmed_prompt(prompt, confirmed_opts) {
        return false;
    }
    !is_confirmed_terminal_shell_prompt(value, confirmed_opts)
}

pub fn should_use_plugin_terminal_completion_provider(
    sensitive_input_active: bool,
    prompt_text: &str,
    allow_host_style_greater_than: bool,
) -> bool {
    !sensitive_input_active
        && !is_sensitive_terminal_challenge(prompt_text)
        && is_confirmed_terminal_shell_prompt(
            prompt_text,
            ConfirmedPromptOptions {
                allow_host_style_greater_than,
            },
        )
}

/// Full third-party plugin completion provider gate matching
/// `components/terminal/TerminalAutocomplete.tsx:109-117` (`04e-003`).
pub fn should_use_plugin_completion_provider_for_session(
    plugin_provider_available: bool,
    allow_external_providers: bool,
    sensitive_input_active: bool,
    prompt_text: &str,
    allow_host_style_greater_than: bool,
) -> bool {
    plugin_provider_available
        && allow_external_providers
        && should_use_plugin_terminal_completion_provider(
            sensitive_input_active,
            prompt_text,
            allow_host_style_greater_than,
        )
}

fn trusted_ordinary_input_label(prompt_text: &str) -> Option<String> {
    let trimmed_end = prompt_text.trim_end();
    let last_ch = trimmed_end.chars().last()?;
    if last_ch != ':' && last_ch != '：' {
        return None;
    }
    let body = trimmed_end[..trimmed_end.len() - last_ch.len_utf8()].trim();
    let collapsed = WHITESPACE_COLLAPSE_RE.replace_all(body, " ").to_lowercase();
    let step1 = LEAD_EN_PROMPT_VERB_RE.replace(&collapsed, "");
    let step2 = LEAD_YOUR_RE.replace(&step1, "");
    let step3 = LEAD_ZH_PROMPT_VERB_RE.replace(&step2, "");
    let final_label = step3.trim();
    if final_label.is_empty() {
        None
    } else {
        Some(final_label.to_owned())
    }
}

pub(crate) fn is_trusted_ordinary_input_prompt_text(prompt_text: &str) -> bool {
    if UNTRUSTED_INPUT_LABEL_RE.is_match(prompt_text) {
        return false;
    }
    let Some(label) = trusted_ordinary_input_label(prompt_text) else {
        return false;
    };
    if UNTRUSTED_INPUT_LABEL_RE.is_match(&label) {
        return false;
    }
    TRUSTED_ORDINARY_INPUT_LABELS.contains(label.as_str())
}

/// Fail-closed sensitive-prompt check for autocomplete `fetchSuggestions`
/// matching `terminalAutocompletePrompt.ts:194-209` (`04e-147`).
pub fn should_block_autocomplete_for_sensitive_prompt(
    sensitive_input_active: bool,
    sensitive_source: Option<SensitiveLatchSource>,
    prompt_text: &str,
) -> bool {
    let explicit_latch =
        sensitive_input_active && sensitive_source == Some(SensitiveLatchSource::Explicit);
    if sensitive_input_active
        && !explicit_latch
        && is_trusted_ordinary_input_prompt_text(prompt_text)
    {
        return false;
    }
    if sensitive_input_active {
        return true;
    }
    is_sensitive_terminal_challenge(prompt_text)
}

#[cfg(test)]
#[path = "prompt_security_tests.rs"]
mod tests;
