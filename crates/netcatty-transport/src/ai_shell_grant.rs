//! Shell command tokenizer, segment splitter, and bash-arity prefix derivation
//! ported 1:1 from `infrastructure/ai/shared/bashArity.ts` and
//! `infrastructure/ai/shared/shellCommandGrant.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

/// Official `BashArity` dictionary (`infrastructure/ai/shared/bashArity.ts`).
static BASH_ARITY: LazyLock<HashMap<&'static str, usize>> = LazyLock::new(|| {
    HashMap::from([
        ("cat", 1),
        ("cd", 1),
        ("chmod", 1),
        ("chown", 1),
        ("cp", 1),
        ("echo", 1),
        ("env", 1),
        ("export", 1),
        ("grep", 1),
        ("kill", 1),
        ("killall", 1),
        ("ln", 1),
        ("ls", 1),
        ("mkdir", 1),
        ("mv", 1),
        ("ps", 1),
        ("pwd", 1),
        ("rm", 1),
        ("rmdir", 1),
        ("sleep", 1),
        ("source", 1),
        ("tail", 1),
        ("touch", 1),
        ("unset", 1),
        ("which", 1),
        ("aws", 3),
        ("az", 3),
        ("bazel", 2),
        ("brew", 2),
        ("bun", 2),
        ("bun run", 3),
        ("bun x", 3),
        ("cargo", 2),
        ("cargo add", 3),
        ("cargo run", 3),
        ("cdk", 2),
        ("cf", 2),
        ("cmake", 2),
        ("composer", 2),
        ("consul", 2),
        ("consul kv", 3),
        ("crictl", 2),
        ("deno", 2),
        ("deno task", 3),
        ("doctl", 3),
        ("docker", 2),
        ("docker builder", 3),
        ("docker compose", 3),
        ("docker container", 3),
        ("docker image", 3),
        ("docker network", 3),
        ("docker volume", 3),
        ("eksctl", 2),
        ("eksctl create", 3),
        ("firebase", 2),
        ("flyctl", 2),
        ("gcloud", 3),
        ("gh", 3),
        ("git", 2),
        ("git config", 3),
        ("git remote", 3),
        ("git stash", 3),
        ("go", 2),
        ("gradle", 2),
        ("helm", 2),
        ("heroku", 2),
        ("hugo", 2),
        ("ip", 2),
        ("ip addr", 3),
        ("ip link", 3),
        ("ip netns", 3),
        ("ip route", 3),
        ("kind", 2),
        ("kind create", 3),
        ("kubectl", 2),
        ("kubectl kustomize", 3),
        ("kubectl rollout", 3),
        ("kustomize", 2),
        ("make", 2),
        ("mc", 2),
        ("mc admin", 3),
        ("minikube", 2),
        ("mongosh", 2),
        ("mysql", 2),
        ("mvn", 2),
        ("ng", 2),
        ("npm", 2),
        ("npm exec", 3),
        ("npm init", 3),
        ("npm run", 3),
        ("npm view", 3),
        ("nvm", 2),
        ("nx", 2),
        ("openssl", 2),
        ("openssl req", 3),
        ("openssl x509", 3),
        ("pip", 2),
        ("pipenv", 2),
        ("pnpm", 2),
        ("pnpm dlx", 3),
        ("pnpm exec", 3),
        ("pnpm run", 3),
        ("poetry", 2),
        ("podman", 2),
        ("podman container", 3),
        ("podman image", 3),
        ("psql", 2),
        ("pulumi", 2),
        ("pulumi stack", 3),
        ("pyenv", 2),
        ("python", 2),
        ("rake", 2),
        ("rbenv", 2),
        ("redis-cli", 2),
        ("rustup", 2),
        ("serverless", 2),
        ("sfdx", 3),
        ("skaffold", 2),
        ("sls", 2),
        ("sst", 2),
        ("swift", 2),
        ("systemctl", 2),
        ("terraform", 2),
        ("terraform workspace", 3),
        ("tmux", 2),
        ("turbo", 2),
        ("ufw", 2),
        ("vault", 2),
        ("vault auth", 3),
        ("vault kv", 3),
        ("vercel", 2),
        ("volta", 2),
        ("wp", 2),
        ("yarn", 2),
        ("yarn dlx", 3),
        ("yarn run", 3),
    ])
});

pub fn bash_arity_prefix(tokens: &[String]) -> Vec<String> {
    for len in (1..=tokens.len()).rev() {
        let joined = tokens[..len].join(" ");
        if let Some(&arity) = BASH_ARITY.get(joined.as_str()) {
            let take = arity.min(tokens.len());
            return tokens[..take].to_vec();
        }
    }
    if tokens.is_empty() {
        return Vec::new();
    }
    vec![tokens[0].clone()]
}

fn is_cwd_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "cd" | "chdir" | "popd" | "pushd" | "push-location" | "set-location"
    )
}

pub fn unquote_shell_token(token: &str) -> String {
    let bytes = token.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' || first == b'\'') && first == last {
            return token[1..token.len() - 1].to_string();
        }
    }
    token.to_string()
}

pub fn tokenize_shell_command(command: &str) -> Vec<String> {
    static TOKEN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:[^\s"']+|"[^"]*"|'[^']*')+"#).unwrap());
    TOKEN_RE
        .find_iter(command)
        .map(|m| unquote_shell_token(m.as_str()))
        .collect()
}

#[derive(Debug, Clone)]
struct HereDocTerminator {
    text: String,
    strip_leading_tabs: bool,
}

fn last_non_whitespace_char(value: &str) -> Option<char> {
    value.chars().rev().find(|c| !c.is_whitespace())
}

fn read_arithmetic_expansion_end(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start) != Some(&'$')
        || chars.get(start + 1) != Some(&'(')
        || chars.get(start + 2) != Some(&'(')
    {
        return None;
    }

    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    let mut index = start + 3;

    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();

        if let Some(q) = quote {
            if ch == '\\' && q != '\'' && next.is_some() {
                index += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
            index += 1;
            continue;
        }

        if ch == '\\' && next.is_some() {
            index += 2;
            continue;
        }

        if matches!(ch, '"' | '\'' | '`') {
            quote = Some(ch);
            index += 1;
            continue;
        }

        if ch == '(' {
            depth += 1;
            index += 1;
            continue;
        }

        if ch == ')' {
            if depth == 1 && next == Some(')') {
                return Some(index + 2);
            }
            if depth > 1 {
                depth -= 1;
            }
        }
        index += 1;
    }

    Some(chars.len())
}

fn has_executable_shell_expansion(segment: &str) -> bool {
    let chars: Vec<char> = segment.chars().collect();
    let mut quote: Option<char> = None;
    let mut index = 0;

    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();

        if let Some(q) = quote {
            if ch == '\\' && q == '"' && next.is_some() {
                index += 2;
                continue;
            }
            if ch == q {
                quote = None;
                index += 1;
                continue;
            }
            if q == '"' && ch == '$' && next == Some('(') {
                return true;
            }
            if q == '"' && ch == '`' {
                return true;
            }
            index += 1;
            continue;
        }

        if ch == '\\' && next.is_some() {
            index += 2;
            continue;
        }

        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            index += 1;
            continue;
        }

        if ch == '`' {
            return true;
        }
        if ch == '$' && next == Some('(') {
            return true;
        }
        if (ch == '<' || ch == '>') && next == Some('(') {
            return true;
        }
        index += 1;
    }

    false
}

fn read_escape_digits<F>(
    chars: &[char],
    start: usize,
    max_len: usize,
    pred: F,
) -> Option<(String, usize)>
where
    F: Fn(char) -> bool,
{
    let mut end = start;
    while end < chars.len() && end < start + max_len && pred(chars[end]) {
        end += 1;
    }
    if end == start {
        return None;
    }
    let digits: String = chars[start..end].iter().collect();
    Some((digits, end - 1))
}

fn read_ansi_c_escape(chars: &[char], backslash_idx: usize) -> (String, usize) {
    let esc_idx = backslash_idx + 1;
    let Some(&ch) = chars.get(esc_idx) else {
        return ("\\".to_string(), backslash_idx);
    };

    let simple = match ch {
        'a' => Some("\x07"),
        'b' => Some("\x08"),
        'e' | 'E' => Some("\x1B"),
        'f' => Some("\x0C"),
        'n' => Some("\n"),
        'r' => Some("\r"),
        't' => Some("\t"),
        'v' => Some("\x0B"),
        '\\' => Some("\\"),
        '\'' => Some("'"),
        '"' => Some("\""),
        '?' => Some("?"),
        _ => None,
    };
    if let Some(s) = simple {
        return (s.to_string(), esc_idx);
    }

    if ch == 'x' {
        if let Some((digits, end)) = read_escape_digits(chars, esc_idx + 1, 2, |c| c.is_ascii_hexdigit()) {
            let s = u32::from_str_radix(&digits, 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default();
            return (s, end);
        }
        return ("\\x".to_string(), esc_idx);
    }

    if ch == 'u' || ch == 'U' {
        let max_len = if ch == 'u' { 4 } else { 8 };
        if let Some((digits, end)) =
            read_escape_digits(chars, esc_idx + 1, max_len, |c| c.is_ascii_hexdigit())
        {
            let s = u32::from_str_radix(&digits, 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default();
            return (s, end);
        }
        return (format!("\\{ch}"), esc_idx);
    }

    if ('0'..='7').contains(&ch) {
        if let Some((digits, end)) = read_escape_digits(chars, esc_idx, 3, |c| ('0'..='7').contains(&c)) {
            let s = u32::from_str_radix(&digits, 8)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_default();
            return (s, end);
        }
    }

    (format!("\\{ch}"), esc_idx)
}

fn read_heredoc_delimiter_word(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut index = start;
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }

    let mut text = String::new();
    let mut quote: Option<char> = None;
    let mut ansi_quote = false;

    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();

        if let Some(q) = quote {
            if ansi_quote && ch == '\\' {
                let (esc_text, end_idx) = read_ansi_c_escape(chars, index);
                text.push_str(&esc_text);
                index = end_idx + 1;
                continue;
            }
            if ch == '\\' && q != '\'' {
                if let Some(n) = next {
                    text.push(n);
                    index += 2;
                    continue;
                }
            }
            if ch == q {
                quote = None;
                ansi_quote = false;
                index += 1;
                continue;
            }
            text.push(ch);
            index += 1;
            continue;
        }

        if ch.is_whitespace() || matches!(ch, ';' | '|' | '&') {
            break;
        }

        if ch == '\\' {
            if let Some(n) = next {
                text.push(n);
                index += 2;
                continue;
            }
        }

        if ch == '$' && matches!(next, Some('\'') | Some('"')) {
            quote = next;
            ansi_quote = next == Some('\'');
            index += 2;
            continue;
        }

        if matches!(ch, '"' | '\'' | '`') {
            quote = Some(ch);
            ansi_quote = false;
            index += 1;
            continue;
        }

        text.push(ch);
        index += 1;
    }

    if text.is_empty() {
        None
    } else {
        Some((text, index))
    }
}

fn extract_heredoc_terminators(segment: &str) -> Vec<HereDocTerminator> {
    let chars: Vec<char> = segment.chars().collect();
    let mut terminators = Vec::new();
    let mut quote: Option<char> = None;
    let mut index = 0;

    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();

        if let Some(q) = quote {
            if ch == '\\' && q != '\'' && next.is_some() {
                index += 2;
                continue;
            }
            if ch == q {
                quote = None;
            }
            index += 1;
            continue;
        }

        if let Some(arith_end) = read_arithmetic_expansion_end(&chars, index) {
            index = arith_end;
            continue;
        }

        if ch == '\\' && next.is_some() {
            index += 2;
            continue;
        }

        if matches!(ch, '"' | '\'' | '`') {
            quote = Some(ch);
            index += 1;
            continue;
        }

        if ch != '<' || next != Some('<') {
            index += 1;
            continue;
        }
        if chars.get(index + 2) == Some(&'<') {
            index += 3;
            continue;
        }

        let strip_leading_tabs = chars.get(index + 2) == Some(&'-');
        let delim_start = index + if strip_leading_tabs { 3 } else { 2 };
        if let Some((text, end_idx)) = read_heredoc_delimiter_word(&chars, delim_start) {
            terminators.push(HereDocTerminator {
                text,
                strip_leading_tabs,
            });
            index = end_idx;
        } else {
            index += 1;
        }
    }

    terminators
}

fn skip_heredoc_bodies(
    chars: &[char],
    start: usize,
    terminators: &[HereDocTerminator],
) -> usize {
    let mut cursor = start;
    for terminator in terminators {
        while cursor < chars.len() {
            let line_end = chars[cursor..]
                .iter()
                .position(|&c| c == '\n')
                .map(|rel| cursor + rel);
            let end = line_end.unwrap_or(chars.len());
            let raw_line: String = chars[cursor..end].iter().collect();
            let line = if terminator.strip_leading_tabs {
                raw_line.trim_start_matches('\t')
            } else {
                raw_line.as_str()
            };
            cursor = line_end.map_or(chars.len(), |p| p + 1);
            if line == terminator.text {
                break;
            }
        }
    }
    cursor
}

pub fn split_shell_command_segments(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut in_comment = false;
    let mut line_heredocs: Vec<HereDocTerminator> = Vec::new();

    let flush = |current: &mut String, segments: &mut Vec<String>| {
        let trimmed = current.trim();
        if !trimmed.is_empty() {
            segments.push(trimmed.to_string());
        }
        current.clear();
    };

    let flush_command_segment = |current: &mut String,
                                 segments: &mut Vec<String>,
                                 line_heredocs: &mut Vec<HereDocTerminator>| {
        line_heredocs.extend(extract_heredoc_terminators(current));
        flush(current, segments);
    };

    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();

        if in_comment {
            if ch == '\n' {
                in_comment = false;
                flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
                let heredocs = std::mem::take(&mut line_heredocs);
                index = if heredocs.is_empty() {
                    index + 1
                } else {
                    skip_heredoc_bodies(&chars, index + 1, &heredocs)
                };
                continue;
            }
            index += 1;
            continue;
        }

        if let Some(q) = quote {
            current.push(ch);
            if ch == '\\' && q != '\'' {
                if let Some(n) = next {
                    current.push(n);
                    index += 2;
                    continue;
                }
            }
            if ch == q {
                quote = None;
            }
            index += 1;
            continue;
        }

        if ch == '\\' && next == Some('\n') {
            index += 2;
            continue;
        }

        if ch == '\\' {
            if let Some(n) = next {
                current.push(ch);
                current.push(n);
                index += 2;
                continue;
            }
        }

        if matches!(ch, '"' | '\'' | '`') {
            quote = Some(ch);
            current.push(ch);
            index += 1;
            continue;
        }

        if let Some(arith_end) = read_arithmetic_expansion_end(&chars, index) {
            for &c in &chars[index..arith_end] {
                current.push(c);
            }
            index = arith_end;
            continue;
        }

        if ch == '#' {
            let prev = current.chars().last();
            if prev.is_none_or(char::is_whitespace) {
                in_comment = true;
                index += 1;
                continue;
            }
        }

        if ch == '\n' {
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            let heredocs = std::mem::take(&mut line_heredocs);
            index = if heredocs.is_empty() {
                index + 1
            } else {
                skip_heredoc_bodies(&chars, index + 1, &heredocs)
            };
            continue;
        }

        if ch == ';' {
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            index += 1;
            continue;
        }

        if ch == '&' && next == Some('&') {
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            index += 2;
            continue;
        }

        if ch == '|' && next == Some('|') {
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            index += 2;
            continue;
        }

        if ch == '&' {
            let prev = last_non_whitespace_char(&current);
            if next == Some('>') || prev == Some('>') || prev == Some('<') {
                current.push(ch);
                index += 1;
                continue;
            }
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            index += 1;
            continue;
        }

        if ch == '|' {
            flush_command_segment(&mut current, &mut segments, &mut line_heredocs);
            index += if next == Some('&') { 2 } else { 1 };
            continue;
        }

        current.push(ch);
        index += 1;
    }

    flush(&mut current, &mut segments);
    segments
}

pub fn extract_grantable_shell_command_segments(command: &str) -> Vec<String> {
    split_shell_command_segments(command)
        .into_iter()
        .filter(|segment| {
            let tokens = tokenize_shell_command(segment);
            let cmd = tokens.first().map(|s| s.to_ascii_lowercase());
            !tokens.is_empty()
                && !cmd
                    .as_deref()
                    .is_some_and(|c| is_cwd_command(c) && !has_executable_shell_expansion(segment))
        })
        .collect()
}

/// OpenCode always-allow patterns: `bash_arity_prefix(tokens) + " *"`.
pub fn build_always_allow_command_patterns(command: &str) -> Vec<String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut seen = HashSet::new();
    let mut patterns = Vec::new();
    for segment in extract_grantable_shell_command_segments(trimmed) {
        let tokens = tokenize_shell_command(&segment);
        let prefix = bash_arity_prefix(&tokens);
        if prefix.is_empty() {
            continue;
        }
        let pat = format!("{} *", prefix.join(" "));
        if seen.insert(pat.clone()) {
            patterns.push(pat);
        }
    }
    patterns
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arity_prefixes_match_official_table() {
        assert_eq!(
            build_always_allow_command_patterns("git checkout main"),
            vec!["git checkout *"]
        );
        assert_eq!(
            build_always_allow_command_patterns("npm run dev"),
            vec!["npm run dev *"]
        );
        assert_eq!(
            build_always_allow_command_patterns("docker compose up -d"),
            vec!["docker compose up *"]
        );
        assert_eq!(
            build_always_allow_command_patterns("ls -la /var/log"),
            vec!["ls *"]
        );
    }

    #[test]
    fn skips_pure_cd_but_keeps_executable_expansion_in_cd() {
        assert_eq!(
            build_always_allow_command_patterns("cd /srv/app && git status"),
            vec!["git status *"]
        );
        assert!(build_always_allow_command_patterns("cd /tmp").is_empty());
        assert_eq!(
            build_always_allow_command_patterns("cd $(pwd)"),
            vec!["cd *"]
        );
    }

    #[test]
    fn preserves_redirections_and_skips_heredoc_bodies() {
        let segs = split_shell_command_segments("cat <<'EOF' > out.txt\nrm -rf /\nEOF\nls 2>&1");
        assert_eq!(segs, vec!["cat <<'EOF' > out.txt", "ls 2>&1"]);
    }
}
