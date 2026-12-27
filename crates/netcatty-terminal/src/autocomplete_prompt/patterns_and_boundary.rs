use super::*;

/// Characters that commonly end a shell prompt (`promptDetectorPatterns.ts:109`).
pub const PROMPT_CHARS: &[char] = &['$', '#', '%', '>', '❯', '❮', '→', '➜', '➤', '⟩', '»', '›'];

pub fn is_prompt_char(c: char) -> bool {
    PROMPT_CHARS.contains(&c)
}

pub fn is_pua_char(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

pub static COMMON_SHELL_COMMANDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "alias", "awk", "az", "brew", "bun", "bundle", "cargo", "cat", "cd", "chmod", "chown",
        "code", "composer", "cp", "curl", "docker", "echo", "emacs", "env", "export", "find",
        "gcloud", "gh", "git", "go", "gradle", "grep", "helm", "java", "javac", "kubectl", "less",
        "ls", "make", "mkdir", "mvn", "mv", "nano", "node", "npm", "npx", "nvim", "php", "pip",
        "pip3", "pnpm", "printf", "python", "python3", "rails", "rm", "rsync", "ruby", "rustc",
        "scp", "screen", "sed", "ssh", "sudo", "tail", "tar", "terraform", "tmux", "touch", "uv",
        "vi", "vim", "yarn",
    ]
    .into_iter()
    .collect()
});

/// Patterns indicating the user is NOT at a shell prompt (vim, pagers, REPLs — `04e-093`).
pub(super) static NON_PROMPT_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"^~$",
        r"^\s*--\s*More\s*--",
        r"^\s*\(END\)",
        r"^:\s*$",
        r"^\s*~\s*$",
        r"^>{1,3}\s",
        r"^\s{4}(?:->|['\x22`]>)\s",
        r"(?i)^(?:mysql|sqlite(?:3)?|redis(?:-cli)?|psql|mariadb)>\s",
        r"(?i)^SQL>\s",
        r"(?i)^(?:sftp|ftp|lftp|ghci|node|mongo|mongosh|deno|irb|pry|julia|scala|gdb|lldb|cqlsh|hive|spark-sql|jshell|ksql|trino|presto|duckdb)>\s",
        r"(?i)^irb\([^)]*\):\d+[:*]?\d*>\s",
        r"(?i)^pry\([^)]*\)>\s",
        r"(?i)^\[\d+\]\s+pry\([^)]*\)>\s",
        r"(?i)^lftp\s+\S+>\s",
        r"^\s{3}\.{3}>\s",
        r"(?i)^cqlsh(?::[\w.-]+)?>\s",
        r"(?i)^(?:hive|spark-sql)\s+\([^)]+\)>\s",
        r"(?i)^(?:\d+:\s*)?jdbc:hive2?://\S+>\s",
        r"(?i)^(?:test|admin|local|config)>\s+(?:db(?:\.|\s*$)|rs\.|print\s*\(|(?:const|let|var|await)\b|\d+\s*[-+*/]\s*\d*)",
        r"(?i)^[\w.-]+:[A-Z]+>\s+(?:db\.|rs\.|exit\b|(?:const|let|var|await)\b|show\s+(?:dbs?|collections|users|roles)|use\s+\w+|it\b)",
        r"(?i)^(?:[\w.-]+\s+){0,5}\[[^\]]+\]\s+[\w.-]+>\s+(?:db\.|rs\.|exit\b|hel(?:p)?\b|print\s*\(|(?:const|let|var|await)\b|\d+\s*[-+*/]\s*\d*|show\s+(?:dbs?|collections|users|roles)|use\s+\w+|it\b)",
        r"(?i)^(?:[\w.-]+\s+){1,5}[\w.-]+>\s+(?:db\.|rs\.|exit\b|hel(?:p)?\b|print\s*\(|(?:const|let|var|await)\b|\d+\s*[-+*/]\s*\d*|show\s+(?:dbs?|collections|users|roles)|use\s+\w+|it\b)",
        r"(?i)^(?:trino|presto)(?::[\w.-]+){1,2}>\s",
        r"(?i)^[\w.-]+@(?:[\w.-]+|\d{1,3}(?:\.\d{1,3}){3}):\d+>\s",
        r"^(?:[\w.-]+|\d{1,3}(?:\.\d{1,3}){3})(?::\d+)(?:\[\d+\])?>\s",
        r"(?i)^MariaDB\s+\[[^\]]+\]>\s",
        r"^[\w.-]+=[#>]\s",
        r"^[\w.-]+[-'\x22][#>]\s",
        r"^[\w.-]+(?:\([^)]*|\*|!|\^|\$[^$]*\$)[#>]\s",
    ]
    .into_iter()
    .map(|pat| Regex::new(pat).expect("valid NON_PROMPT_PATTERN"))
    .collect()
});

pub(super) static PROGRAM_INPUT_LABEL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}][\p{L}\p{N} ._'()-]{0,59}$").unwrap());

pub(super) static ORDINARY_INPUT_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:e-?mail(?: address)?|user(?: ?name| ?id)?|login(?: name)?|(?:full )?name|account(?: name)?|邮箱|电子邮箱|电子邮件|用户名|用户|姓名|账号|帐户|账户|登录名)$").unwrap()
});

pub(super) static SECRET_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:secret|passphrase|password|pin)\b").unwrap());

pub(super) static LEAD_EN_VERB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:please\s+)?(?:enter|input|type)\s+(?:your\s+)?").unwrap());
pub(super) static LEAD_YOUR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^your\s+").unwrap());
pub(super) static LEAD_ZH_VERB_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:请输入|请|输入)").unwrap());
pub(super) static WS_COLLAPSE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

pub(super) static WINDOWS_DRIVE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z]:[\\/]").unwrap());
pub(super) static WINDOWS_PS_DRIVE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^PS\s+[A-Za-z]:[\\/]").unwrap());
pub(super) static WINDOWS_PATH_PROMPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)^(?:(?:[^\s@\\/:<>|"]+\\)?[^\s@\\/:<>|"]+@[^\s@:\\/<>|"]+[ \t]+)?(?:PS\s+(?:(?:Microsoft\.PowerShell\.Core\\)?FileSystem::)?(?:[A-Za-z][\w.-]*:[\\/]|\\\\[^\\\s]+\\[^\\<>\r\n]+)|(?:[A-Za-z]:[\\/]|\\\\[^\\\s]+\\[^\\<>\r\n]+))[^<>\r\n]*> ?"#).unwrap()
});
pub(super) static WINDOWS_OPENSSH_CMD_PROMPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:(?:[^\s@\\/:<>|"]+\\)?[^\s@\\/:<>|"]+@[^\s@:\\/<>|"]+[ \t]+)?[A-Za-z]:(?:\\[^<>"|\r\n]*)?>$"#).unwrap()
});
pub(super) static LEADING_CLOCK_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d[ \t]+").unwrap());
pub(super) static ANDROID_COLON_PATH_PROMPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^:(?:~(?:/[^#$\n\r]*)?|/[^#$\n\r]*)[ \t]?[#$]$").unwrap());
pub(super) static WINDOWS_SHELL_PROMPT_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)[A-Za-z]:\\").unwrap());

pub(super) static BARE_DIR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.-]+$").unwrap());
pub(super) static GIT_STATUS_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^git:\([^)]*\)$").unwrap());
pub(super) static STATUS_SYMBOL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[+$#%>!?*]$").unwrap());
pub(super) static ROOT_SLASH_PROMPT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|\s)[\w.@-]*:/(?:[^\s]*/)?$").unwrap());
pub(super) static BARE_MONGO_NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:test|admin|local|config)$").unwrap());
pub(super) static MAC_HOST_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\w.-]+:(\S)").unwrap());
pub(super) static MAC_USER_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\w.-]+[$#] ").unwrap());
pub(super) static MAC_ALIAS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([\p{L}\p{N}._~ -]+?) ([\w.-]+[$#] )").unwrap());

/// Strip a single leading 24-hour `HH:MM:SS ` clock prefix for prompt recognition only (`#4839`).
pub fn strip_leading_clock_prefix(line: &str) -> &str {
    LEADING_CLOCK_PREFIX_RE
        .find(line)
        .map(|m| &line[m.end()..])
        .unwrap_or(line)
}

/// Recognize Android mksh / BusyBox ash empty-hostname colon-path prompts (`:/data/ssh/root #`,
/// `:~ $`, `:/data/My Folder #`, `:/path#`) matching Electron `#4800`/`#4853`.
pub fn is_android_colon_path_prompt(line: &str) -> bool {
    let trimmed = strip_leading_clock_prefix(line.trim_end());
    ANDROID_COLON_PATH_PROMPT_RE.is_match(trimmed)
}

/// Recognize Windows `cmd.exe` prompts including Windows OpenSSH `[DOMAIN\]user@host C:\...>` (`#4851`).
pub fn is_windows_openssh_cmd_prompt(line: &str) -> bool {
    WINDOWS_OPENSSH_CMD_PROMPT_RE.is_match(line.trim_end())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptBufferLine {
    pub text: String,
    pub is_wrapped: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptDetectionResult {
    pub is_at_prompt: bool,
    pub prompt_text: String,
    pub user_input: String,
    pub cursor_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlignedPromptResult {
    pub prompt: PromptDetectionResult,
    pub aligned_typed: Option<String>,
    pub allow_external_providers: bool,
}

pub fn is_non_prompt_line(line_text: &str) -> bool {
    NON_PROMPT_PATTERNS.iter().any(|p| p.is_match(line_text))
}

pub(super) fn leading_shell_command_word(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    let end = trimmed
        .find(|c: char| c.is_whitespace())
        .unwrap_or(trimmed.len());
    let word = &trimmed[..end];
    if !word.is_empty() && BARE_DIR_RE.is_match(word) {
        Some(word)
    } else {
        None
    }
}

pub(super) fn starts_with_common_shell_command(text: &str) -> bool {
    leading_shell_command_word(text).is_some_and(|w| COMMON_SHELL_COMMANDS.contains(w))
}

pub(super) fn colon_label_text(prompt_text: &str) -> Option<&str> {
    if prompt_text.is_empty() || prompt_text.chars().count() > 80 {
        return None;
    }
    if is_sensitive_terminal_challenge(prompt_text) || SECRET_WORD_RE.is_match(prompt_text) {
        return None;
    }
    let trimmed_end = prompt_text.trim_end();
    let marker = trimmed_end.chars().last()?;
    if marker != ':' && marker != '：' {
        return None;
    }
    let label = trimmed_end[..trimmed_end.len() - marker.len_utf8()].trim();
    if !PROGRAM_INPUT_LABEL_RE.is_match(label) || starts_with_common_shell_command(label) {
        return None;
    }
    Some(label)
}

pub(super) fn is_colon_label_prompt_text(prompt_text: &str) -> bool {
    colon_label_text(prompt_text).is_some()
}

pub fn is_program_input_prompt_text(prompt_text: &str) -> bool {
    let Some(label) = colon_label_text(prompt_text) else {
        return false;
    };
    let collapsed = WS_COLLAPSE_RE.replace_all(label, " ").to_lowercase();
    let s1 = LEAD_EN_VERB_RE.replace(&collapsed, "");
    let s2 = LEAD_YOUR_RE.replace(&s1, "");
    let s3 = LEAD_ZH_VERB_RE.replace(&s2, "");
    ORDINARY_INPUT_LABEL_RE.is_match(s3.trim())
}

/// Cell-column width of a string (accounting for wide CJK/emoji chars).
pub fn string_cell_width(text: &str) -> usize {
    text.chars()
        .map(|c| c.width().unwrap_or(0))
        .sum()
}

/// Slice a terminal row string by visual cell columns `[start_cell, end_cell)` (`#2813`).
pub fn slice_string_by_cell_columns(
    text: &str,
    start_cell: usize,
    end_cell: Option<usize>,
) -> String {
    let mut col = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if let Some(end) = end_cell {
            if col >= end && w > 0 {
                break;
            }
            if col >= end && w == 0 {
                break;
            }
        }
        if col >= start_cell {
            if let Some(end) = end_cell {
                if col + w <= end {
                    out.push(ch);
                } else {
                    break;
                }
            } else {
                out.push(ch);
            }
        }
        col += w;
    }
    out
}

pub(super) fn is_specific_shell_prompt_candidate(prompt_text: &str, allow_gt: bool) -> bool {
    if is_program_input_prompt_text(prompt_text) {
        return true;
    }
    let trimmed = prompt_text.trim();
    if !allow_gt && (trimmed.ends_with('>') || trimmed.ends_with('›')) {
        return false;
    }
    trimmed.chars().count() >= 6 && trimmed.contains(['@', ':', '\\', '/', '~', ']', ')'])
}

pub(super) fn is_likely_no_space_shell_prompt_text(prompt_text: &str) -> bool {
    let trimmed = prompt_text.trim();
    if matches!(trimmed, "root#" | "root%" | "root$") {
        return true;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() < 3 {
        return false;
    }
    let marker = *chars.last().unwrap();
    if !is_prompt_char(marker) && !is_pua_char(marker) {
        return false;
    }
    let prev = chars[chars.len() - 2];
    matches!(prev, '~' | ':' | '/' | '\\' | ']' | ')')
}

pub(super) fn is_themed_prompt_text(prompt_text: &str) -> bool {
    prompt_text.chars().any(|c| {
        is_pua_char(c) || matches!(c, '❯' | '❮' | '→' | '➜' | '➤' | '⟩' | '»' | '›')
    })
}

pub(super) fn is_prompt_path_decoration(trimmed: &str) -> bool {
    trimmed == "~"
        || trimmed.starts_with("~/")
        || trimmed.starts_with('/')
        || WINDOWS_DRIVE_PREFIX_RE.is_match(trimmed)
        || trimmed.contains('\\')
}

pub(super) fn is_prompt_bare_directory_text(trimmed: &str) -> bool {
    if trimmed.starts_with("./") || trimmed.starts_with("../") {
        return false;
    }
    BARE_DIR_RE.is_match(trimmed)
}

pub(super) fn is_prompt_status_token(token: &str) -> bool {
    GIT_STATUS_TOKEN_RE.is_match(token)
        || STATUS_SYMBOL_RE.is_match(token)
        || token == "✗"
        || token == "✔"
}

pub(super) fn is_prompt_status_text(trimmed: &str) -> bool {
    let mut parts = trimmed.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    let rest: Vec<&str> = parts.collect();
    if rest.is_empty() {
        return false;
    }
    if !is_prompt_bare_directory_text(first) && !is_prompt_path_decoration(first) {
        return false;
    }
    rest.iter().all(|t| is_prompt_status_token(t))
}

pub(super) fn is_prompt_status_decoration(extra: &str) -> bool {
    extra.chars().next().is_some_and(char::is_whitespace)
        && extra.chars().last().is_some_and(char::is_whitespace)
        && is_prompt_status_text(extra.trim())
}

pub(super) fn is_prompt_decoration_extra(extra: &str, prompt_text: &str) -> bool {
    let trimmed = extra.trim();
    if trimmed.is_empty() || !is_themed_prompt_text(prompt_text) {
        return false;
    }
    if starts_with_common_shell_command(extra) {
        return false;
    }
    let single_word_trailing_space = extra.chars().last().is_some_and(char::is_whitespace)
        && trimmed.split_whitespace().count() == 1;
    if single_word_trailing_space {
        return is_prompt_path_decoration(trimmed)
            || (is_prompt_bare_directory_text(trimmed)
                && !starts_with_common_shell_command(trimmed));
    }
    if is_prompt_status_decoration(extra) {
        return true;
    }
    extra.chars().any(is_pua_char)
}

pub(super) fn prev_char_before(s: &str, byte_idx: usize) -> Option<(usize, char)> {
    s[..byte_idx].char_indices().next_back()
}

pub(super) fn get_boundary_marker_byte_idx(line_text: &str, boundary: usize) -> Option<usize> {
    if boundary == 0 || boundary > line_text.len() {
        return None;
    }
    let (last_idx, last_ch) = prev_char_before(line_text, boundary)?;
    if last_ch == ' ' {
        prev_char_before(line_text, last_idx).map(|(i, _)| i)
    } else {
        Some(last_idx)
    }
}

pub(super) fn is_embedded_prompt_marker_at(line_text: &str, marker_idx: usize) -> bool {
    if marker_idx == 0 {
        return false;
    }
    let Some(marker) = line_text[marker_idx..].chars().next() else {
        return false;
    };
    if !matches!(marker, '#' | '%' | '>' | '$') {
        return false;
    }
    let Some((_, prev)) = prev_char_before(line_text, marker_idx) else {
        return false;
    };
    !(prev.is_whitespace() || matches!(prev, '~' | ':' | ']' | ')' | '}'))
}

pub(super) fn is_embedded_prompt_marker(line_text: &str, boundary: usize) -> bool {
    get_boundary_marker_byte_idx(line_text, boundary)
        .is_some_and(|idx| is_embedded_prompt_marker_at(line_text, idx))
}

pub(super) fn get_final_prompt_boundary(prompt_text: &str) -> Option<usize> {
    let trimmed_end_len = prompt_text.trim_end().len();
    if trimmed_end_len == 0 {
        return None;
    }
    let (marker_idx, marker) = prev_char_before(prompt_text, trimmed_end_len)?;
    if !is_prompt_char(marker) && !is_pua_char(marker) {
        return None;
    }
    let after_marker = marker_idx + marker.len_utf8();
    let next_ch = prompt_text[after_marker..].chars().next();
    match next_ch {
        None => Some(after_marker),
        Some(' ') => Some(after_marker + 1),
        Some(_) => None,
    }
}

pub(super) fn ends_at_final_prompt_boundary(prompt_text: &str) -> bool {
    get_final_prompt_boundary(prompt_text)
        .is_some_and(|b| prompt_text[b..].trim().is_empty())
}

pub(super) fn has_swallowed_command_after_prompt(prompt_text: &str, prompt_boundary: usize) -> bool {
    let candidate = prompt_text[..prompt_boundary].trim_end();
    let Some((final_idx, final_ch)) = candidate.char_indices().next_back() else {
        return false;
    };
    for (i, ch) in candidate.char_indices() {
        if i >= final_idx {
            break;
        }
        if !is_prompt_char(ch) && !is_pua_char(ch) {
            continue;
        }
        let next_idx = i + ch.len_utf8();
        let next_ch = candidate[next_idx..].chars().next();
        if matches!(next_ch, None | Some(' ')) {
            continue;
        }
        let earlier = &candidate[..next_idx];
        if is_likely_no_space_shell_prompt_text(earlier) {
            return true;
        }
        if is_embedded_prompt_marker_at(candidate, i) {
            continue;
        }
        if !is_specific_shell_prompt_candidate(earlier, false) {
            continue;
        }
        if let Some(nc) = next_ch {
            if is_prompt_char(nc) || is_pua_char(nc) {
                return true;
            }
        }
        if starts_with_common_shell_command(&candidate[next_idx..]) {
            return true;
        }
        if final_ch != '$' {
            return true;
        }
    }
    false
}

pub(super) fn can_supersede_themed_prompt_boundary(
    line_text: &str,
    prev_boundary: usize,
    marker_idx: usize,
) -> bool {
    if prev_boundary > marker_idx || !is_themed_prompt_text(&line_text[..prev_boundary]) {
        return false;
    }
    let raw_between = &line_text[prev_boundary..marker_idx];
    let between = raw_between.trim();
    between.is_empty()
        || is_prompt_path_decoration(between)
        || is_prompt_status_text(between)
        || (raw_between.chars().next().is_some_and(char::is_whitespace)
            && is_prompt_bare_directory_text(between))
}

pub(super) fn is_spaced_prompt_segment(line_text: &str, boundary: usize) -> bool {
    let Some(marker_idx) = get_boundary_marker_byte_idx(line_text, boundary) else {
        return false;
    };
    let Some((_, prev)) = prev_char_before(line_text, marker_idx) else {
        return false;
    };
    if prev != ' ' {
        return false;
    }
    let Some(marker) = line_text[marker_idx..].chars().next() else {
        return false;
    };
    line_text[marker_idx + marker.len_utf8()..].starts_with(' ')
}

/// Native Windows CMD & PowerShell path prompt boundary (`04e-096`).
pub fn find_windows_path_prompt_boundary(line_text: &str) -> Option<usize> {
    WINDOWS_PATH_PROMPT_RE.find(line_text).map(|m| m.end())
}

pub(super) fn find_program_input_prompt_boundary(line_text: &str) -> Option<usize> {
    let trimmed_end = line_text.trim_end();
    let mut last = None;
    for (count, (i, ch)) in trimmed_end.char_indices().enumerate() {
        if count >= 200 {
            break;
        }
        if ch != ':' && ch != '：' {
            continue;
        }
        let after = i + ch.len_utf8();
        let next = line_text[after..].chars().next();
        if !matches!(next, None | Some(' ')) {
            continue;
        }
        let boundary = if next == Some(' ') { after + 1 } else { after };
        if is_colon_label_prompt_text(&line_text[..boundary]) {
            last = Some(boundary);
        }
    }
    last
}

/// Find the byte index where user input starts after a shell prompt (`04e-098`).
pub fn find_prompt_boundary(
    line_text: &str,
    mac_shell_cwd: Option<&str>,
    before_edit: Option<usize>,
) -> Option<usize> {
    if let Some(win) = find_windows_path_prompt_boundary(line_text) {
        return Some(win);
    }
    if let Some(cwd) = mac_shell_cwd {
        if let Some(m) = MAC_HOST_PREFIX_RE.find(line_text) {
            let colon_end = m.end() - m.as_str().chars().last().unwrap().len_utf8();
            let rest = &line_text[colon_end..];
            let basename = cwd.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("/");
            let alias = MAC_ALIAS_RE
                .captures(rest)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str());
            let dir = if rest.starts_with(&format!("{basename} ")) {
                Some(basename)
            } else {
                alias
            };
            if let Some(directory) = dir {
                if rest.starts_with(&format!("{directory} ")) {
                    let offset = colon_end + directory.len() + 1;
                    if let Some(user_m) = MAC_USER_SUFFIX_RE.find(&line_text[offset..]) {
                        let boundary = offset + user_m.end();
                        if before_edit.is_none_or(|limit| boundary <= limit) {
                            return Some(boundary);
                        }
                    }
                }
            }
        }
    }

    let trimmed_end = line_text.trim_end();
    let line_char_len = trimmed_end.chars().count();
    let scan_limit = line_char_len.min(200);
    let ambiguous_scan_limit = scan_limit.min(((line_char_len * 60) / 100).max(40));

    let mut last_standard_boundary: Option<usize> = None;
    let mut last_pua_boundary: Option<usize> = None;

    for (char_idx, (i, ch)) in trimmed_end.char_indices().enumerate() {
        if char_idx >= scan_limit {
            break;
        }
        let is_standard = is_prompt_char(ch);
        let is_pua = !is_standard && is_pua_char(ch);
        if !is_standard && !is_pua {
            continue;
        }

        if (ch == '>' || ch == '›') && char_idx >= ambiguous_scan_limit {
            continue;
        }
        if (ch == '>' || ch == '›')
            && last_standard_boundary.is_some_and(|prev_b| {
                line_text[..i].trim().chars().any(char::is_whitespace)
                    && !is_embedded_prompt_marker(line_text, prev_b)
                    && !can_supersede_themed_prompt_boundary(line_text, prev_b, i)
            })
        {
            continue;
        }

        let after_ch = i + ch.len_utf8();
        let next_ch = line_text[after_ch..].chars().next();
        if !matches!(next_ch, None | Some(' ')) {
            let prev_ch = prev_char_before(line_text, i).map(|(_, c)| c);
            let win_path_gt = ch == '>'
                && char_idx > 1
                && (matches!(prev_ch, Some('\\' | '/'))
                    || WINDOWS_DRIVE_PREFIX_RE.is_match(line_text));
            if !win_path_gt {
                continue;
            }
        }

        if ch == '$' {
            let prefix_before_dollar = &line_text[..i];
            let prev = prev_char_before(line_text, i).map(|(_, c)| c);
            let is_root_or_slash_prompt = prev == Some('/')
                && !prefix_before_dollar.contains("://")
                && (prefix_before_dollar == "/"
                    || ROOT_SLASH_PROMPT_RE.is_match(prefix_before_dollar));
            if i > 0
                && (matches!(prev, Some('=' | ':'))
                    || (prev == Some('/') && !is_root_or_slash_prompt))
            {
                continue;
            }
            let effective_prefix = strip_leading_clock_prefix(prefix_before_dollar);
            let seen_space = effective_prefix.contains(' ');
            if seen_space
                && !(matches!(prev, Some(']' | ')' | ' ' | '~')) || is_root_or_slash_prompt)
            {
                continue;
            }
        }

        let boundary = if next_ch == Some(' ') {
            after_ch + 1
        } else {
            after_ch
        };
        let candidate_prompt = &line_text[..boundary];
        if is_standard && has_swallowed_command_after_prompt(candidate_prompt, boundary) {
            continue;
        }
        if is_standard {
            if let Some(prev_b) = last_standard_boundary {
                let marker_idx = get_boundary_marker_byte_idx(line_text, boundary).unwrap_or(i);
                let themed_can_supersede =
                    can_supersede_themed_prompt_boundary(line_text, prev_b, marker_idx);
                let can_supersede = matches!(ch, '$' | '#' | '%' | '>' | '›')
                    && (is_embedded_prompt_marker(line_text, prev_b)
                        || is_spaced_prompt_segment(line_text, prev_b)
                        || themed_can_supersede)
                    && (themed_can_supersede
                        || is_specific_shell_prompt_candidate(
                            candidate_prompt,
                            ch == '>' || ch == '›',
                        ));
                if !can_supersede {
                    continue;
                }
            }
            last_standard_boundary = Some(boundary);
        } else {
            last_pua_boundary = Some(boundary);
        }
    }

    last_standard_boundary
        .or(last_pua_boundary)
        .or_else(|| find_program_input_prompt_boundary(line_text))
}

pub(super) fn wrapped_cursor_prefix(
    lines: &[PromptBufferLine],
    cursor_row: usize,
    cursor_col: usize,
) -> Option<String> {
    let line = lines.get(cursor_row)?;
    if !line.is_wrapped || cursor_row == 0 {
        return None;
    }
    let mut prompt_row = cursor_row - 1;
    while prompt_row > 0 && lines[prompt_row].is_wrapped {
        prompt_row -= 1;
    }
    let mut prefix = String::new();
    for row in prompt_row..cursor_row {
        prefix.push_str(&lines[row].text);
    }
    prefix.push_str(&slice_string_by_cell_columns(&line.text, 0, Some(cursor_col)));
    Some(prefix)
}

