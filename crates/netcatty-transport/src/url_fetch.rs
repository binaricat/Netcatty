//! HTTPS page fetch for the Catty `url_fetch` tool.
//!
//! Only public `https` URLs are accepted. Embedded credentials, private or
//! loopback hosts, metadata endpoints, and redirects that leave HTTPS or enter
//! those hosts are rejected. The body is capped before it is clipped to the
//! requested character budget.

use reqwest::Client;
use serde_json::{Value, json};
use std::time::Duration;

use crate::types::TransportError;

const DEFAULT_CHARS: usize = 50_000;
const MAX_CHARS: usize = 200_000;
const MAX_BYTES: usize = 2_000_000;

pub fn prepare_https_url(raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Enter an https URL.".to_string())?;
    if url.scheme() != "https" {
        return Err("Only HTTPS URLs can be fetched.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs with embedded credentials are not fetched.".into());
    }
    if is_blocked_fetch_host(url.host_str().unwrap_or("")) {
        return Err("URL host is not in the allowed list.".into());
    }
    Ok(url)
}

/// `isAllowedFetchUrl(url, true)`: public HTTPS only. Private, loopback, and
/// metadata hosts stay blocked on the initial URL and on every redirect.
pub fn redirect_block_reason(url: &reqwest::Url) -> Option<&'static str> {
    if url.scheme() != "https" {
        return Some("Redirect left HTTPS.");
    }
    if is_blocked_fetch_host(url.host_str().unwrap_or("")) {
        return Some("Redirect target is not allowed.");
    }
    None
}

fn is_blocked_fetch_host(hostname: &str) -> bool {
    let host = hostname.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host == "metadata.google.internal" {
        return true;
    }
    is_private_ip(&host)
}

fn is_private_ip(ip: &str) -> bool {
    if ip == "::1" || ip == "0.0.0.0" || ip == "::" {
        return true;
    }
    if ip.starts_with("fc") || ip.starts_with("fd") {
        return true;
    }
    if ip.starts_with("fe8") || ip.starts_with("fe9") || ip.starts_with("fea") || ip.starts_with("feb") {
        return true;
    }
    if let Some(mapped) = ip.strip_prefix("::ffff:") {
        return is_private_ip(mapped);
    }
    let parts: Vec<&str> = ip.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|part| part.chars().all(|ch| ch.is_ascii_digit())) {
        let octets: Vec<u32> = parts.iter().filter_map(|part| part.parse().ok()).collect();
        if octets.len() != 4 {
            return false;
        }
        let (a, b) = (octets[0], octets[1]);
        return a == 10
            || (a == 172 && (16..=31).contains(&b))
            || (a == 192 && b == 168)
            || a == 127
            || (a == 169 && b == 254)
            || (a == 100 && (64..=127).contains(&b))
            || a == 0;
    }
    false
}

/// Clip on Unicode scalar boundaries. Returns the text and whether it was shortened.
pub fn clip_text(text: &str, max_chars: usize) -> (String, bool) {
    let max_chars = max_chars.clamp(1, MAX_CHARS);
    let mut end = text.len();
    for (count, (index, _)) in text.char_indices().enumerate() {
        if count == max_chars {
            end = index;
            break;
        }
    }
    let truncated = end < text.len();
    (text[..end].to_string(), truncated)
}

pub fn character_budget(max_length: Option<i64>) -> usize {
    match max_length {
        Some(value) if value > 0 => (value as usize).min(MAX_CHARS),
        Some(_) => 1,
        None => DEFAULT_CHARS,
    }
}

pub async fn fetch(raw_url: &str, max_length: Option<i64>) -> Result<Value, TransportError> {
    let url = prepare_https_url(raw_url).map_err(TransportError::Protocol)?;
    let budget = character_budget(max_length);
    let client = crate::http_proxy::apply_http_network_proxy(
        Client::builder()
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 3 {
                    return attempt.error(std::io::Error::other("Too many redirects."));
                }
                if let Some(reason) = redirect_block_reason(attempt.url()) {
                    return attempt.error(std::io::Error::other(reason));
                }
                attempt.follow()
            }))
            .timeout(Duration::from_secs(20))
            .user_agent("Netcatty"),
    )?
    .build()
    .map_err(|error| TransportError::Io(error.to_string()))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| TransportError::Io(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(TransportError::Protocol(format!("HTTP {status}")));
    }
    let final_url = response.url().clone();
    if let Some(reason) = redirect_block_reason(&final_url) {
        return Err(TransportError::Protocol(reason.into()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| TransportError::Io(error.to_string()))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_BYTES {
            return Err(TransportError::Protocol("Response exceeds 2MB.".into()));
        }
        body.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&body);
    let (content, truncated) = clip_text(&text, budget);
    Ok(json!({
        "ok": true,
        "url": final_url.as_str(),
        "status": status.as_u16(),
        "content": content,
        "truncated": truncated,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_policy_rejects_other_schemes_and_embedded_credentials() {
        assert!(prepare_https_url("http://example.com").is_err());
        assert!(prepare_https_url("https://user:secret@example.com/a").is_err());
        assert!(prepare_https_url("not a url").is_err());
        let url = prepare_https_url(" https://example.com/docs ").unwrap();
        assert_eq!(url.as_str(), "https://example.com/docs");
        for blocked in [
            "https://127.0.0.1/latest",
            "https://10.1.2.3/a",
            "https://192.168.1.1/",
            "https://172.16.0.1/",
            "https://169.254.169.254/",
            "https://100.64.0.1/",
            "https://localhost/",
            "https://metadata.google.internal/computeMetadata/v1/",
            "https://[::1]/",
            "https://[fd00::1]/",
        ] {
            assert!(prepare_https_url(blocked).is_err(), "{blocked}");
        }
        assert!(prepare_https_url("https://172.15.0.1/").is_ok());
        assert!(prepare_https_url("https://8.8.8.8/").is_ok());
        let private = reqwest::Url::parse("https://127.0.0.1/").unwrap();
        assert_eq!(redirect_block_reason(&private), Some("Redirect target is not allowed."));
        let plain = reqwest::Url::parse("http://example.com/").unwrap();
        assert_eq!(redirect_block_reason(&plain), Some("Redirect left HTTPS."));
        let public = reqwest::Url::parse("https://example.com/next").unwrap();
        assert_eq!(redirect_block_reason(&public), None);
    }

    #[test]
    fn clip_text_stops_on_a_character_boundary() {
        let (text, truncated) = clip_text("héllö", 3);
        assert_eq!(text, "hél");
        assert!(truncated);
        assert_eq!(character_budget(None), 50_000);
        assert_eq!(character_budget(Some(0)), 1);
        assert_eq!(character_budget(Some(9_000_000)), 200_000);
    }
}
