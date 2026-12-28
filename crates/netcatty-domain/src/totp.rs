//! RFC 6238 TOTP code generation, `otpauth://totp` URI parser, and safe keyboard-interactive
//! auto-submit planner matching `../netcatty/domain/totp.shared.cjs`.

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Regex;
use totp_rs::{Algorithm, Secret, TOTP};
use url::Url;
use zeroize::Zeroizing;

use crate::error::DomainError;

const MIN_SECRET_BYTES: usize = 10;
const MAX_SECRET_BYTES: usize = 128;
const MAX_PROMPT_PATTERN_LENGTH: usize = 200;
const MAX_PROMPT_SUBJECT_LENGTH: usize = 1024;
const NEAR_EXPIRY_ROLLOVER_MS: u64 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpAlgorithm {
    Sha1,
    Sha256,
    Sha512,
}

impl TotpAlgorithm {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sha1 => "SHA1",
            Self::Sha256 => "SHA256",
            Self::Sha512 => "SHA512",
        }
    }

    fn to_totp_rs(self) -> Algorithm {
        match self {
            Self::Sha1 => Algorithm::SHA1,
            Self::Sha256 => Algorithm::SHA256,
            Self::Sha512 => Algorithm::SHA512,
        }
    }
}

/// Parsed & validated TOTP configuration with zeroized secret bytes.
#[derive(Clone)]
pub struct ParsedTotp {
    pub secret: Zeroizing<Vec<u8>>,
    pub algorithm: TotpAlgorithm,
    pub digits: usize,
    pub period: u64,
    pub issuer: String,
    pub label: String,
    pub canonical_uri: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpCode {
    pub code: String,
    pub seconds_remaining: u64,
    pub period: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpSubmissionPlan {
    pub code: String,
    pub delay_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TotpAutoSubmitDecision {
    Skip,
    Fail,
    Submit(TotpSubmissionPlan),
}

/// A manual fill computes the code only when the user presses the button.
#[derive(Clone)]
pub struct ManualTotp(std::sync::Arc<ParsedTotp>);
impl std::fmt::Debug for ManualTotp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ManualTotp")
    }
}
impl ManualTotp {
    pub fn from_input(input: &str) -> Option<Self> {
        TotpEngine::parse_input(input)
            .ok()
            .map(|parsed| Self(std::sync::Arc::new(parsed)))
    }
    pub fn code_at(&self, time_ms: u64) -> Option<String> {
        TotpEngine::generate_at(&self.0, time_ms)
            .ok()
            .map(|v| v.code)
    }
    pub fn current(&self) -> Option<String> {
        self.code_at(chrono::Utc::now().timestamp_millis().try_into().ok()?)
    }
}

pub struct TotpEngine;

impl TotpEngine {
    /// Parse either an `otpauth://totp/...` URI or a raw Base32 secret.
    /// Explicitly rejects `hotp` and `otpauth-migration:` payloads.
    pub fn parse_input(input: &str) -> Result<ParsedTotp, DomainError> {
        let text = input.trim();
        if text.is_empty() {
            return Err(DomainError::Totp("empty TOTP input".into()));
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("otpauth-migration:") {
            return Err(DomainError::Totp(
                "otpauth-migration QR payloads are not supported".into(),
            ));
        }
        if lower.starts_with("otpauth:") {
            return Self::parse_otpauth_uri(text);
        }
        Self::parse_raw_secret(text)
    }

    pub fn parse_raw_secret(secret_b32: &str) -> Result<ParsedTotp, DomainError> {
        let secret = decode_base32(secret_b32)?;
        validate_secret_len(&secret)?;
        let canonical_uri = build_otpauth_uri(&secret, TotpAlgorithm::Sha1, 6, 30, "", "");
        Ok(ParsedTotp {
            secret: Zeroizing::new(secret),
            algorithm: TotpAlgorithm::Sha1,
            digits: 6,
            period: 30,
            issuer: String::new(),
            label: String::new(),
            canonical_uri,
        })
    }

    pub fn parse_otpauth_uri(uri: &str) -> Result<ParsedTotp, DomainError> {
        let parsed =
            Url::parse(uri).map_err(|e| DomainError::Totp(format!("invalid otpauth URI: {e}")))?;
        let kind = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if kind == "hotp" {
            return Err(DomainError::Totp("HOTP is not supported; use TOTP".into()));
        }
        if kind != "totp" {
            return Err(DomainError::Totp(format!(
                "unsupported otpauth type '{kind}'"
            )));
        }

        // URLSearchParams.get returns the first value even when a key is repeated.
        let first = |key: &str| {
            parsed
                .query_pairs()
                .find(|(name, _)| name == key)
                .map(|(_, v)| v.into_owned())
        };
        let algo_param = first("algorithm").filter(|value| !value.is_empty());
        let digits_param = first("digits");
        let period_param = first("period");
        let issuer_param = first("issuer").unwrap_or_default().trim().to_owned();
        let secret_str = first("secret").unwrap_or_default();
        let secret = decode_base32(&secret_str)?;
        validate_secret_len(&secret)?;

        let algorithm = match algo_param
            .unwrap_or_else(|| "SHA1".to_string())
            .replace('-', "")
            .to_ascii_uppercase()
            .as_str()
        {
            "SHA1" => TotpAlgorithm::Sha1,
            "SHA256" => TotpAlgorithm::Sha256,
            "SHA512" => TotpAlgorithm::Sha512,
            other => {
                return Err(DomainError::Totp(format!(
                    "unsupported TOTP algorithm '{other}'"
                )));
            }
        };

        let digits: usize = match digits_param.as_deref().map(str::trim) {
            None | Some("") => 6,
            Some(s) => s
                .parse()
                .map_err(|_| DomainError::Totp(format!("invalid digits '{s}'")))?,
        };
        if !(6..=8).contains(&digits) {
            return Err(DomainError::Totp(format!(
                "digits must be 6..=8, got {digits}"
            )));
        }

        let period: u64 = match period_param.as_deref().map(str::trim) {
            None | Some("") => 30,
            Some(s) => s
                .parse()
                .map_err(|_| DomainError::Totp(format!("invalid period '{s}'")))?,
        };
        if !(1..=300).contains(&period) {
            return Err(DomainError::Totp(format!(
                "period must be 1..=300, got {period}"
            )));
        }

        // The reference decodes a URL path component, where '+' and '&' are literal.
        let raw_label = parsed.path().strip_prefix('/').unwrap_or(parsed.path());
        let decoded = percent_decode_str(raw_label)
            .decode_utf8()
            .map_err(|_| DomainError::Totp("invalid UTF-8 in account label".into()))?;
        let mut issuer = issuer_param;
        let mut label = decoded.trim().to_owned();
        if issuer.is_empty() {
            if let Some((prefix, rest)) = label.split_once(':') {
                issuer = prefix.trim().to_owned();
                label = rest.trim().to_owned();
            }
        } else if let Some((index, _)) = label
            .match_indices(':')
            .find(|(i, _)| label[..*i].to_lowercase() == issuer.to_lowercase())
        {
            label = label[index + 1..].trim().to_owned();
        }

        let canonical_uri = build_otpauth_uri(&secret, algorithm, digits, period, &issuer, &label);
        Ok(ParsedTotp {
            secret: Zeroizing::new(secret),
            algorithm,
            digits,
            period,
            issuer,
            label,
            canonical_uri,
        })
    }

    /// Generate RFC 6238 TOTP code at `timestamp_ms` (Unix epoch milliseconds).
    pub fn generate_at(parsed: &ParsedTotp, timestamp_ms: u64) -> Result<TotpCode, DomainError> {
        let totp = TOTP::new_unchecked(
            parsed.algorithm.to_totp_rs(),
            parsed.digits,
            1,
            parsed.period,
            parsed.secret.to_vec(),
            if parsed.issuer.is_empty() {
                None
            } else {
                Some(parsed.issuer.clone())
            },
            if parsed.label.is_empty() {
                "TOTP".to_string()
            } else {
                parsed.label.clone()
            },
        );
        let secs = timestamp_ms / 1000;
        let code = totp.generate(secs);
        let period_ms = parsed.period * 1000;
        let into = timestamp_ms % period_ms;
        let remaining_ms = if into == 0 {
            period_ms
        } else {
            period_ms - into
        };
        Ok(TotpCode {
            code,
            seconds_remaining: remaining_ms.div_ceil(1000),
            period: parsed.period,
        })
    }

    /// Plan submission, rolling over to the next window when `<= 2000ms` remain.
    pub fn plan_submission(
        parsed: &ParsedTotp,
        timestamp_ms: u64,
    ) -> Result<TotpSubmissionPlan, DomainError> {
        let period_ms = parsed.period * 1000;
        let into = timestamp_ms % period_ms;
        let remaining_ms = if into == 0 {
            period_ms
        } else {
            period_ms - into
        };
        if remaining_ms <= NEAR_EXPIRY_ROLLOVER_MS {
            let next = Self::generate_at(parsed, timestamp_ms + remaining_ms)?;
            Ok(TotpSubmissionPlan {
                code: next.code,
                delay_ms: remaining_ms,
            })
        } else {
            let current = Self::generate_at(parsed, timestamp_ms)?;
            Ok(TotpSubmissionPlan {
                code: current.code,
                delay_ms: 0,
            })
        }
    }

    /// Validate a host editor pattern with the same engine and length limit used at login.
    pub fn valid_prompt_pattern(pattern: &str) -> bool {
        let pattern = pattern.trim();
        prompt_regexes(pattern).is_some()
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) fn unsupported_prompt_syntax(pattern: &str) -> bool {
        let pattern = pattern.trim();
        pattern.encode_utf16().count() <= MAX_PROMPT_PATTERN_LENGTH
            && Regex::new(pattern).is_ok()
            && !Self::valid_prompt_pattern(pattern)
    }

    /// Check whether a keyboard-interactive prompt is safe to auto-answer with TOTP.
    /// Never auto-answers SMS, email, RADIUS, push, or confirmation prompts.
    pub fn is_auto_submittable_prompt(
        prompts: &[&str],
        name: &str,
        instructions: &str,
        custom_pattern: Option<&str>,
    ) -> bool {
        if prompts.len() != 1 {
            return false;
        }
        let prompt_text = prompts[0];
        let context = [name, instructions, prompt_text].join("\n");
        if is_excluded_prompt(prompt_text) || is_excluded_prompt(&context) {
            return false;
        }

        if prompt_text.encode_utf16().count() <= MAX_PROMPT_SUBJECT_LENGTH
            && custom_pattern
                .map(str::trim)
                .filter(|pattern| !pattern.is_empty())
                .and_then(prompt_regexes)
                .is_some_and(|(original, ascii)| {
                    original.is_match(prompt_text)
                        && ascii.is_none_or(|re| re.is_match(prompt_text))
                })
        {
            return true;
        }

        // U+0085 is whitespace in Rust but not in Electron's JavaScript \s.
        let trimmed = prompt_text.trim_end_matches(|c: char| c.is_whitespace() && c != '\u{85}');
        matches!(
            trimmed,
            "[OTP Code]:" | "[MFA auth]:" | "Verification code:"
        )
    }

    /// Full auto-submit planner matching `totp.shared.cjs:planTotpAutoSubmit`.
    pub fn plan_auto_submit(
        uri: &str,
        prompts: &[&str],
        name: &str,
        instructions: &str,
        custom_pattern: Option<&str>,
        auto_submit: Option<bool>,
        timestamp_ms: u64,
    ) -> TotpAutoSubmitDecision {
        if auto_submit == Some(false) || uri.is_empty() || uri.starts_with("enc:v1:") {
            return TotpAutoSubmitDecision::Skip;
        }
        if !Self::is_auto_submittable_prompt(prompts, name, instructions, custom_pattern) {
            return TotpAutoSubmitDecision::Skip;
        }
        let Ok(parsed) = Self::parse_input(uri) else {
            return TotpAutoSubmitDecision::Fail;
        };
        match Self::plan_submission(&parsed, timestamp_ms) {
            Ok(plan) => TotpAutoSubmitDecision::Submit(plan),
            Err(_) => TotpAutoSubmitDecision::Fail,
        }
    }
}

// Keep the original gate as well: negation can turn a narrower class into
// a wider match. This is a conservative subset, not a RE2JS implementation.
fn prompt_regexes(pattern: &str) -> Option<(Regex, Option<Regex>)> {
    if pattern.encode_utf16().count() > MAX_PROMPT_PATTERN_LENGTH {
        return None;
    }
    let original = Regex::new(pattern).ok()?;
    let mut ascii = String::new();
    let mut chars = pattern.chars().peekable();
    let mut in_class = false;
    while let Some(c) = chars.next() {
        if c != '\\' {
            match c {
                '[' if in_class => return None,
                '[' => in_class = true,
                ']' if !in_class => return None,
                ']' => in_class = false,
                '&' | '~' | '-' if in_class && chars.peek() == Some(&c) => return None,
                '(' if !in_class && chars.peek() == Some(&'?') => {
                    // In particular, extended mode changes escaping and comments.
                    let mut flags = chars
                        .clone()
                        .skip(1)
                        .take_while(|ch| !matches!(ch, ':' | ')'));
                    if !flags.all(|ch| "imsU-".contains(ch)) {
                        return None;
                    }
                }
                _ => (),
            }
            ascii.push(c);
            continue;
        }
        match chars.next() {
            Some('d') => ascii.push_str("[0-9]"),
            Some('D') => ascii.push_str("[^0-9]"),
            Some('w') => ascii.push_str("[A-Za-z0-9_]"),
            Some('W') => ascii.push_str("[^A-Za-z0-9_]"),
            Some('s') => ascii.push_str(r"[\t\n\x0c\r ]"),
            Some('S') => ascii.push_str(r"[^\t\n\x0c\r ]"),
            Some('b') if !in_class && chars.peek() != Some(&'{') => ascii.push_str(r"(?-u:\b)"),
            Some('B') if !in_class => ascii.push_str(r"(?-u:\B)"),
            Some(other) if !other.is_alphanumeric() || "afnrtAzx".contains(other) => {
                ascii.extend(['\\', other]);
            }
            _ => return None,
        }
    }
    let guard = if ascii == pattern {
        None
    } else {
        Some(Regex::new(&ascii).ok()?)
    };
    Some((original, guard))
}

fn is_excluded_prompt(text: &str) -> bool {
    let lc = text.to_ascii_lowercase();
    lc.contains("sms")
        || lc.contains("email")
        || lc.contains("e-mail")
        || lc.contains("passkey")
        || lc.contains("mfa_custom")
        || lc.contains("option>")
        || lc.contains("短信")
        || lc.contains("邮件")
        || lc.contains("郵件")
        || lc.contains("radius")
        || lc.contains("push")
        || lc.contains("(y/n)")
        || lc.contains("[y/n]")
        || lc.contains("select an option")
        || lc.contains("enter your choice")
}

fn decode_base32(input: &str) -> Result<Vec<u8>, DomainError> {
    let cleaned: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.is_empty() {
        return Err(DomainError::Totp("empty base32 secret".into()));
    }
    Secret::Encoded(cleaned)
        .to_bytes()
        .map_err(|e| DomainError::Totp(format!("invalid base32 secret: {e}")))
}

fn encode_base32(bytes: &[u8]) -> String {
    Secret::Raw(bytes.to_vec()).to_encoded().to_string()
}

fn validate_secret_len(bytes: &[u8]) -> Result<(), DomainError> {
    if bytes.len() < MIN_SECRET_BYTES || bytes.len() > MAX_SECRET_BYTES {
        return Err(DomainError::Totp(format!(
            "secret length must be {MIN_SECRET_BYTES}..={MAX_SECRET_BYTES} bytes, got {}",
            bytes.len()
        )));
    }
    Ok(())
}

fn build_otpauth_uri(
    secret: &[u8],
    algorithm: TotpAlgorithm,
    digits: usize,
    period: u64,
    issuer: &str,
    label: &str,
) -> String {
    let account = if !label.is_empty() {
        label
    } else if !issuer.is_empty() {
        issuer
    } else {
        "TOTP"
    };
    let path_label =
        if !issuer.is_empty() && !label.is_empty() && !label.starts_with(&format!("{issuer}:")) {
            format!("{issuer}:{label}")
        } else {
            account.to_string()
        };
    // JavaScript encodeURIComponent leaves these nine punctuation characters unescaped.
    const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(39)
        .remove(b'(')
        .remove(b')');
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("secret", &encode_base32(secret))
        .append_pair("algorithm", algorithm.as_str())
        .append_pair("digits", &digits.to_string())
        .append_pair("period", &period.to_string());
    if !issuer.is_empty() {
        query.append_pair("issuer", issuer);
    }
    format!(
        "otpauth://totp/{}?{}",
        utf8_percent_encode(&path_label, COMPONENT),
        query.finish()
    )
}

#[cfg(test)]
mod editor_tests {
    use super::*;

    #[test]
    fn custom_prompt_classes_follow_electron_without_replacing_builtins() {
        let matches =
            |pat, prompt| TotpEngine::is_auto_submittable_prompt(&[prompt], "", "", Some(pat));
        assert!(!matches("  ", "Lab 3:"));
        assert!(matches(r"^Lab \d:$", "Lab 3:"));
        assert!(!matches(r"^Lab \d:$", "Lab ３:"));
        assert!(!matches(r"^\w+$", "中文"));
        assert!(!matches(r"^a\sb$", "a\u{a0}b"));
        assert!(matches(r"^中文[\d]+$", "中文3"));
        assert!(matches(r"^\\d$", r"\d"));
        assert!(matches(r"^\[\d\]$", "[3]"));
        assert!(!matches(r"^[^\D]$", "３"));
        assert!(!matches(r"^\D$", "３"));
        assert!(matches(r"^[^\d]$", "x"));
        assert!(!matches(r"^[a\d]$", "３"));
        assert!(matches(r"^\bLab\b", "Lab:"));
        assert!(!matches(r"\b中文\b", "中文"));
        assert!(!matches(r"a\B中", "a中"));
        assert!(!matches(r"^Lab$", "Verification code:\u{85}"));
        for pat in [
            r"[a&&b]",
            r"[a--b]",
            r"[a~~b]",
            r"[a[b]]",
            r"(?x)a",
            r"\p{L}",
            r"\b{start}",
        ] {
            assert!(!TotpEngine::valid_prompt_pattern(pat), "{pat}");
            assert!(!matches(pat, "a"));
            assert!(matches(pat, "Verification code:"));
        }
        assert!(matches(r"^Lab \d:$", "Verification code:"));
        assert!(!matches(r".*", "SMS"));
    }

    #[test]
    fn authenticator_account_names_roundtrip_with_the_reference_preview() {
        let cases = [
            (
                "AB:Alice+Dev&Ops",
                "",
                "AB%3AAlice%2BDev%26Ops",
                "AB",
                "Alice+Dev&Ops",
                "AB",
                "263420",
            ),
            (
                "%E5%AE%9E%E9%AA%8C%3AOps%2BOne%26Two%3F%23%2F",
                "&issuer=%E5%AE%9E%E9%AA%8C",
                "%E5%AE%9E%E9%AA%8C%3AOps%2BOne%26Two%3F%23%2F",
                "实验",
                "Ops+One&Two?#/",
                "%E5%AE%9E%E9%AA%8C",
                "263420",
            ),
            (
                "A%20B%3AX!%27()*~",
                "&issuer=A+B",
                "A%20B%3AX!'()*~",
                "A B",
                "X!'()*~",
                "A+B",
                "263420",
            ),
            (
                "Company%3AMiXeD",
                "&issuer=Company&issuer=Ignored&digits=7&digits=8",
                "Company%3AMiXeD",
                "Company",
                "MiXeD",
                "Company",
                "3263420",
            ),
            (
                "%C3%89QUIPE%3AName",
                "&issuer=%C3%A9quipe",
                "%C3%A9quipe%3AName",
                "équipe",
                "Name",
                "%C3%A9quipe",
                "263420",
            ),
        ];
        for (path, query, canonical_path, issuer, label, encoded_issuer, code) in cases {
            let original = format!("otpauth://totp/{path}?secret=GEZDGNBVGY3TQOJQ{query}");
            let saved = format!(
                "otpauth://totp/{canonical_path}?secret=GEZDGNBVGY3TQOJQ&algorithm=SHA1&digits={}&period=30&issuer={encoded_issuer}",
                code.len()
            );
            for value in [&original, &saved] {
                let p = TotpEngine::parse_input(value).unwrap();
                assert_eq!((&p.issuer[..], &p.label[..]), (issuer, label));
                assert_eq!(p.canonical_uri, saved);
                let preview = TotpEngine::generate_at(&p, 59_000).unwrap();
                assert_eq!(preview.code, code);
                assert_eq!(preview.seconds_remaining, 1);
                let next = TotpEngine::generate_at(&p, 60_000).unwrap();
                assert_eq!(next.seconds_remaining, 30);
                assert_ne!(next.code, code);
            }
        }
    }
}
