//! Visible chat errors as classified by infrastructure/ai/errorClassifier.ts.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiChatError {
    #[serde(rename = "type", default = "unknown")]
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub retryable: bool,
}

fn unknown() -> String {
    "unknown".into()
}

static PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:/Users/|/home/|/tmp/|/var/|[A-Z]:\\)[^\s"'`,;)}\]>]*"#).unwrap()
});
static SECRET_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)https?://[^\s"']*[?&](?:key|token|api_key|apikey|secret|access_token|auth)=[^\s"']*"#).unwrap()
});
static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:HTTP\s*|status(?:Code)?\s*[:=]?\s*|code\s*[:=]\s*)([45]\d{2})\b").unwrap()
});
static ENTITY_TOO_LARGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\brequest entity too large\b").unwrap());
static SIZE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b413\b(.*?)\b(?:payload|request|too large|entity)\b").unwrap()
});
static PARSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:expected '[^']+' to be an? |invalid json response\b|type validation failed\b)",
    )
    .unwrap()
});
static HTML: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)<!doctype html|<html[ >]|<center>\s*<h1>").unwrap());

fn http_status(raw: &str) -> Option<u16> {
    STATUS
        .captures(raw)
        .and_then(|m| m[1].parse::<u16>().ok())
        .or_else(|| {
            let digits = raw.get(..3)?;
            let rest = raw.get(3..)?;
            if !digits.starts_with(['4', '5'])
                || rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                || rest.trim_start().starts_with("ms")
            {
                return None;
            }
            digits.parse().ok()
        })
}

pub fn request_too_large(status: Option<u16>, raw: &str) -> bool {
    status == Some(413)
        || ENTITY_TOO_LARGE.is_match(raw)
        || SIZE
            .captures(raw)
            .is_some_and(|m| !m[1].trim_start().starts_with("ms"))
}

pub fn classify(message: &str) -> AiChatError {
    let raw = message.trim();
    let raw = if raw.is_empty() { "Unknown error" } else { raw };
    let redacted = SECRET_URL.replace_all(raw, "<url-redacted>");
    let redacted = PATH.replace_all(&redacted, "<path>");
    let mut safe = String::new();
    let mut units = 0;
    for ch in redacted.chars() {
        units += ch.len_utf16();
        if units > 500 {
            safe.push_str("...");
            break;
        }
        safe.push(ch);
    }
    let status = http_status(raw);
    let lower = raw.to_ascii_lowercase();
    let (kind, retryable, detail) = if request_too_large(status, raw)
    {
        ("network",false,"Request too large (HTTP 413). The AI gateway rejected the payload — this usually means the request body exceeded the proxy's size limit (for example nginx `client_max_body_size`). Try sending a shorter message, fewer/smaller attachments, or raising the proxy limit.".into())
    } else if let Some(code @ (502..=504)) = status {
        (
            "network",
            true,
            format!(
                "AI gateway error (HTTP {code}). The proxy in front of the provider returned an error — the upstream AI service may be unreachable or timing out."
            ),
        )
    } else if lower.starts_with("<head")
        || lower.starts_with("<body")
        || lower.starts_with("<html")
        || HTML.is_match(raw)
    {
        ("provider",false,"The server returned an HTML error page instead of a JSON response. This almost always means a proxy (nginx / CDN / gateway) between you and the AI provider intercepted the request — commonly due to a size limit, auth failure, or the upstream service being down.".into())
    } else if PARSE.is_match(raw) {
        ("provider",false,"The AI response could not be parsed as a valid chat completion. A proxy may have replaced or truncated the response body, or the provider returned a non-standard format. If you just sent a large request, check for a request-size limit on any intermediate proxy.".into())
    } else {
        return AiChatError {
            kind: unknown(),
            retryable: false,
            message: safe,
        };
    };
    AiChatError {
        kind: kind.into(),
        retryable,
        message: format!("{detail}\n\nRaw: {safe}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn request_size_retries_accept_only_the_original_gateway_signals() {
        assert!(request_too_large(Some(413), ""));
        assert!(request_too_large(Some(400), "<h1>Request Entity Too Large</h1>"));
        assert!(request_too_large(Some(400), "<h1>413 Payload Too Large</h1>"));
        for body in ["request lasted 413 ms and the next request failed", "413 backrequest", "request entity too largely"] {
            assert!(!request_too_large(Some(400), body), "{body}");
        }
    }

    #[test]
    fn classifies_gateway_timing_size_parse_and_redacts_credentials_and_paths() {
        for status in [502, 503, 504] {
            let e = classify(&format!("AI HTTP {status}: unavailable"));
            assert_eq!(e.kind, "network");
            assert!(e.retryable);
        }
        for raw in [
            "502 ms",
            "retry after 502 ms",
            "received 413 ms before request ended",
        ] {
            assert_eq!(classify(raw).kind, "unknown");
        }
        for raw in ["request entity too large", "SDK: 413 payload rejected"] {
            assert!(!classify(raw).retryable);
            assert_eq!(classify(raw).kind, "network");
        }
        for raw in [
            "<html>bad gateway",
            "Expected 'choices' to be an array.",
            "Invalid JSON response",
        ] {
            assert_eq!(classify(raw).kind, "provider");
        }
        assert_eq!(
            classify(
                "failed /Users/example/file at https://example.invalid?q=1&key=demo&auth=another"
            )
            .message,
            "failed <path> at <url-redacted>"
        );
        assert_eq!(classify(&"猫".repeat(700)).message.chars().count(), 503);
    }
}
