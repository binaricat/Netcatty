//! Model-visible secret redaction ported 1:1 from
//! `infrastructure/ai/harness/modelSecretRedaction.ts` (`06c-158`, `06c-159`, `06c-160`).

use std::collections::HashSet;
use std::sync::LazyLock;

use parking_lot::Mutex;
use regex::Regex;
use serde_json::{Map, Value};

pub const REDACTED: &str = "[REDACTED]";

static REVERSIBLE_SESSIONS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Only bypass legacy masking when a fail-closed model privacy boundary owns this chat.
pub fn set_reversible_model_privacy(chat_session_id: &str, enabled: bool) {
    let mut set = REVERSIBLE_SESSIONS.lock();
    if enabled {
        set.insert(chat_session_id.to_string());
    } else {
        set.remove(chat_session_id);
    }
}

pub fn has_reversible_model_privacy(chat_session_id: Option<&str>) -> bool {
    chat_session_id
        .filter(|s| !s.is_empty())
        .is_some_and(|id| REVERSIBLE_SESSIONS.lock().contains(id))
}

static BEARER_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(Bearer)\s+[A-Za-z0-9._~+/=-]{8,}").unwrap());
static URL_CREDENTIAL_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)([a-z][a-z0-9+.-]*://[^\s:/@]+:)([^\s@]+)(@)").unwrap());
static SECRET_CLI_FLAG_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(--(?:password|passwd|passphrase|pwd|token|secret|api-key|access-key|secret-key|private-key))\s+(?:"[^"]+"|'[^']+'|[^\s]+)"#,
    )
    .unwrap()
});
static WELL_KNOWN_TOKEN_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9_-]{20,})\b").unwrap());
static SECRET_KEY_SUFFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:password|passwd|passphrase|pwd|token|secret|apikey|accesskey|secretkey|privatekey|credential|credentials)$",
    )
    .unwrap()
});
static SECRET_NAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^[A-Za-z0-9_.-]*(?:password|passwd|passphrase|pwd|token|secret|api[_-]?key|access[_-]?key|secret[_-]?key|private[_-]?key|credential)[A-Za-z0-9_.-]*$",
    )
    .unwrap()
});

pub fn is_secret_key(key: &str) -> bool {
    let normalized: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    SECRET_KEY_SUFFIX_RE.is_match(&normalized)
}

/// Redact PEM private key blocks: `-----BEGIN <LABEL> PRIVATE KEY----- ... -----END <LABEL> PRIVATE KEY-----`
/// (Rust `regex` lacks backreferences `\1`, so we match exact label pairs safely without backtracking).
fn redact_pem_private_keys(input: &str, marker: &str) -> String {
    const BEGIN_PREFIX: &str = "-----BEGIN ";
    const SUFFIX: &str = "-----";
    if !input.contains(BEGIN_PREFIX) {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(rel) = input[cursor..].find(BEGIN_PREFIX) {
        let start = cursor + rel;
        let label_start = start + BEGIN_PREFIX.len();
        if let Some(end_rel) = input[label_start..].find(SUFFIX) {
            let label = &input[label_start..label_start + end_rel];
            let valid_label = label.ends_with("PRIVATE KEY")
                && label
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' ');
            if valid_label {
                let after_header = label_start + end_rel + SUFFIX.len();
                let end_marker = format!("-----END {label}-----");
                if let Some(end_pos_rel) = input[after_header..].find(&end_marker) {
                    out.push_str(&input[cursor..start]);
                    out.push_str(marker);
                    cursor = after_header + end_pos_rel + end_marker.len();
                    continue;
                }
            }
        }
        out.push_str(&input[cursor..label_start]);
        cursor = label_start;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Redact quoted, JSON, and unquoted secret assignments matching official patterns:
/// 1) `("key"|"key") [:|=] ("val"|'val')` -> preserves quotes around key and value
/// 2) `key [:|=] ("val"|'val')` -> preserves quotes around value
/// 3) `key [:|=] val` -> replaces unquoted value with `[REDACTED]`
fn redact_secret_assignments(input: &str, marker: &str, mut mask: impl FnMut(std::ops::Range<usize>)) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    let is_ident = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');

    while i < len {
        // Case 1: Quoted key `["']<secret_key>["']\s*[:=]\s*["']<val>["']`
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let kq = bytes[i];
            if let Some(close_rel) = input[i + 1..].find(kq as char) {
                let key = &input[i + 1..i + 1 + close_rel];
                if SECRET_NAME_RE.is_match(key) {
                    let mut p = i + 1 + close_rel + 1;
                    while p < len && bytes[p].is_ascii_whitespace() {
                        p += 1;
                    }
                    if p < len && (bytes[p] == b':' || bytes[p] == b'=') {
                        let sep = bytes[p] as char;
                        let mut q = p + 1;
                        while q < len && bytes[q].is_ascii_whitespace() {
                            q += 1;
                        }
                        if q < len && (bytes[q] == b'"' || bytes[q] == b'\'') {
                            let vq = bytes[q];
                            let mut r = q + 1;
                            let mut escaped = false;
                            while r < len {
                                if escaped {
                                    escaped = false;
                                } else if bytes[r] == b'\\' {
                                    escaped = true;
                                } else if bytes[r] == vq {
                                    break;
                                }
                                r += 1;
                            }
                            if r < len && bytes[r] == vq {
                                mask(q + 1..r);
                                out.push(kq as char);
                                out.push_str(key);
                                out.push(kq as char);
                                out.push(sep);
                                out.push(vq as char);
                                if r > q + 1 || marker != "*" {
                                    out.push_str(marker);
                                }
                                out.push(vq as char);
                                i = r + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }

        // Case 2 & 3: Word-boundary unquoted key
        let at_word_boundary = i == 0 || !is_ident(bytes[i - 1]);
        if at_word_boundary && is_ident(bytes[i]) {
            let start = i;
            let mut end = i;
            while end < len && is_ident(bytes[end]) {
                end += 1;
            }
            let key = &input[start..end];
            if SECRET_NAME_RE.is_match(key) {
                let mut p = end;
                while p < len && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                if p < len && (bytes[p] == b':' || bytes[p] == b'=') {
                    let sep = bytes[p] as char;
                    let mut q = p + 1;
                    while q < len && bytes[q].is_ascii_whitespace() {
                        q += 1;
                    }
                    if q < len && (bytes[q] == b'"' || bytes[q] == b'\'') {
                        let vq = bytes[q];
                        let mut r = q + 1;
                        let mut escaped = false;
                        while r < len {
                            if escaped {
                                escaped = false;
                            } else if bytes[r] == b'\\' {
                                escaped = true;
                            } else if bytes[r] == vq {
                                break;
                            }
                            r += 1;
                        }
                        if r < len && bytes[r] == vq {
                            mask(q + 1..r);
                            out.push_str(key);
                            out.push(sep);
                            out.push(vq as char);
                            if r > q + 1 || marker != "*" {
                                out.push_str(marker);
                            }
                            out.push(vq as char);
                            i = r + 1;
                            continue;
                        }
                    } else if q < len {
                        let mut r = q;
                        while r < len
                            && !bytes[r].is_ascii_whitespace()
                            && !matches!(bytes[r], b'"' | b'\'' | b',' | b';')
                        {
                            r += 1;
                        }
                        if r > q {
                            mask(q..r);
                            out.push_str(key);
                            out.push(sep);
                            out.push_str(marker);
                            i = r;
                            continue;
                        }
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Redacts likely credentials only on data that is about to become model-visible.
pub fn redact_secrets_for_model(value: &str, chat_session_id: Option<&str>) -> String {
    if has_reversible_model_privacy(chat_session_id) || value.is_empty() {
        return value.to_string();
    }
    mask_secrets(value, REDACTED)
}

/// Saved-output cursors refer to the original page. A short match can expand
/// into a long marker, so retry with a compact marker instead of losing its tail.
pub(super) fn redact_page(value: &str, chat: &str, limit: usize) -> String {
    if has_reversible_model_privacy(Some(chat)) {
        return value.to_owned();
    }
    let masked = mask_secrets(value, REDACTED);
    if masked.encode_utf16().count() > limit {
        mask_secrets(value, "*")
    } else {
        masked
    }
}

fn mask_secrets(value: &str, marker: &str) -> String {
    let s = redact_pem_private_keys(value, marker);
    let replacement = format!("$1 {marker}");
    let s = BEARER_PATTERN.replace_all(&s, replacement.as_str());
    let s = URL_CREDENTIAL_PATTERN.replace_all(&s, format!("$1{marker}$3"));
    let s = redact_secret_assignments(&s, marker, |_| {});
    let s = SECRET_CLI_FLAG_PATTERN.replace_all(&s, replacement.as_str());
    let s = WELL_KNOWN_TOKEN_PATTERN.replace_all(&s, marker);
    s.into_owned()
}

/// Source ranges for independent replacements on one terminal line. Reject interacting
/// passes or normalization unless replay reproduces the entire trusted masked line.
pub fn terminal_mask_ranges(input: &str, masked: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let mut ranges = Vec::new();
    redact_secret_assignments(input, REDACTED, |range| ranges.push(range));
    for pattern in [&*BEARER_PATTERN, &*SECRET_CLI_FLAG_PATTERN] {
        for captures in pattern.captures_iter(input) {
            ranges.push(captures.get(1)?.end() + 1..captures.get(0)?.end());
        }
    }
    for captures in URL_CREDENTIAL_PATTERN.captures_iter(input) {
        ranges.push(captures.get(2)?.range());
    }
    ranges.extend(WELL_KNOWN_TOKEN_PATTERN.find_iter(input).map(|m| m.range()));
    ranges.sort_unstable_by_key(|r| r.start);
    let mut cursor = 0;
    let mut rest = masked;
    for range in &ranges {
        if range.is_empty() { return None; }
        rest = rest.strip_prefix(input.get(cursor..range.start)?)?.strip_prefix(REDACTED)?;
        cursor = range.end;
    }
    (rest == input.get(cursor..)?).then_some(ranges)
}

/// Recursively redacts model-visible JSON values without mutating the source value.
pub fn redact_secrets_in_value_for_model(value: &Value, chat_session_id: Option<&str>) -> Value {
    if has_reversible_model_privacy(chat_session_id) {
        return value.clone();
    }
    match value {
        Value::String(s) => Value::String(redact_secrets_for_model(s, chat_session_id)),
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|entry| redact_secrets_in_value_for_model(entry, chat_session_id))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_secret_key(k) {
                    out.insert(k.clone(), Value::String(REDACTED.to_string()));
                } else {
                    out.insert(k.clone(), redact_secrets_in_value_for_model(v, chat_session_id));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn terminal_masks_use_source_matches_not_placeholder_positions() {
        let input = "[REDACTED] Bearer ABCD1234 https://u:xyz@example.org --passwd 'four' TOKEN=五 sk-01234567890123456789";
        let safe = redact_secrets_for_model(input, None);
        let ranges = terminal_mask_ranges(input, &safe).unwrap();
        let parts: Vec<_> = ranges.into_iter().map(|r| &input[r]).collect();
        assert_eq!(parts, ["ABCD1234", "xyz", "'four'", "五", "sk-01234567890123456789"]);
        assert!(terminal_mask_ranges(input, "[REDACTED]").is_none());
        let nested = "TOKEN=sk-01234567890123456789";
        assert!(terminal_mask_ranges(nested, &redact_secrets_for_model(nested, None)).is_none());
    }

    #[test]
    fn redacts_pem_bearer_url_assignments_cli_flags_and_well_known_tokens() {
        let pem = "prefix\n-----BEGIN OPENSSH PRIVATE KEY-----\nabc123\n-----END OPENSSH PRIVATE KEY-----\nsuffix";
        assert_eq!(
            redact_secrets_for_model(pem, None),
            "prefix\n[REDACTED]\nsuffix"
        );

        let bearer = "Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";
        assert_eq!(
            redact_secrets_for_model(bearer, None),
            "Authorization: Bearer [REDACTED]"
        );

        let url = "postgres://admin:supersecret@db.internal:5432/prod";
        assert_eq!(
            redact_secrets_for_model(url, None),
            "postgres://admin:[REDACTED]@db.internal:5432/prod"
        );

        let json_like = r#"{"api_key": "sk-proj-12345678901234567890", "name": "ok"}"#;
        let masked = redact_secrets_for_model(json_like, None);
        assert!(masked.contains("[REDACTED]"));
        assert!(!masked.contains("sk-proj-12345678901234567890"));
        assert!(masked.contains("\"name\": \"ok\""));

        let cli = "mysql -u root --password 'my pass' --token ghp_123456789012345678901234";
        let masked_cli = redact_secrets_for_model(cli, None);
        assert!(!masked_cli.contains("my pass"));
        assert!(!masked_cli.contains("ghp_123456789012345678901234"));
        assert_eq!(
            redact_secrets_for_model("pwd --pwd-help --PWD 'blue sky' end", None),
            "pwd --pwd-help --PWD [REDACTED] end"
        );
    }

    #[test]
    fn recursively_redacts_secret_keys_and_honors_reversible_privacy_opt_out() {
        let payload = json!({
            "host": "prod-1",
            "password": "plain",
            "telnetPassword": "tpass",
            "nested": {
                "apiKey": "secret-val",
                "cmd": "curl -H 'Authorization: Bearer abcdef123456' https://example.com"
            }
        });
        let redacted = redact_secrets_in_value_for_model(&payload, None);
        assert_eq!(redacted["host"], "prod-1");
        assert_eq!(redacted["password"], "[REDACTED]");
        assert_eq!(redacted["telnetPassword"], "[REDACTED]");
        assert_eq!(redacted["nested"]["apiKey"], "[REDACTED]");
        assert!(
            redacted["nested"]["cmd"]
                .as_str()
                .unwrap()
                .contains("Bearer [REDACTED]")
        );

        set_reversible_model_privacy("chat-rev-1", true);
        assert!(has_reversible_model_privacy(Some("chat-rev-1")));
        assert_eq!(
            redact_secrets_in_value_for_model(&payload, Some("chat-rev-1")),
            payload
        );
        set_reversible_model_privacy("chat-rev-1", false);
        assert!(!has_reversible_model_privacy(Some("chat-rev-1")));
    }
}
