//! External SDK session identity (`domain/sdkSessionIdentity.shared.cjs`).
//!
//! A version-1 payload is percent-encoded after `netcatty-sdk-session:`. Missing
//! runtimes default to `sdk`. Grok `cli` and `headless` aliases become `streaming-json`.

use serde::Deserialize;
use serde_json::{Value, json};

pub const SDK_SESSION_ID_PREFIX: &str = "netcatty-sdk-session:";

pub fn normalize_cursor_auth_mode(auth_mode: Option<&str>) -> Option<&'static str> {
    match auth_mode {
        Some("cli-login") => Some("cli-login"),
        Some("api-key") => Some("api-key"),
        _ => None,
    }
}

pub fn normalize_cursor_cli_mode(cli_mode: Option<&str>) -> Option<&'static str> {
    match cli_mode {
        Some("ask") => Some("ask"),
        Some("agent") => Some("agent"),
        _ => None,
    }
}

pub fn normalize_sdk_runtime(runtime: Option<&str>) -> &'static str {
    match runtime.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "app-server" => "app-server",
        "acp" => "acp",
        "streaming-json" | "cli" | "headless" => "streaming-json",
        _ => "sdk",
    }
}

pub fn encode_sdk_session_identity(
    session_id: &str,
    sdk_backend: Option<&str>,
    bin_path: Option<&str>,
    runtime: Option<&str>,
    auth_mode: Option<&str>,
    cli_mode: Option<&str>,
) -> String {
    let Some(backend) = sdk_backend.filter(|value| !value.is_empty()) else {
        return session_id.to_string();
    };
    if session_id.is_empty() {
        return session_id.to_string();
    }
    let mut payload = json!({
        "v": 1,
        "id": session_id,
        "backend": backend,
        "binPath": bin_path.unwrap_or(""),
        "runtime": normalize_sdk_runtime(runtime.or(Some("sdk"))),
    });
    if let Some(mode) = normalize_cursor_auth_mode(auth_mode) {
        payload["authMode"] = json!(mode);
    }
    if let Some(mode) = normalize_cursor_cli_mode(cli_mode) {
        payload["cliMode"] = json!(mode);
    }
    format!(
        "{SDK_SESSION_ID_PREFIX}{}",
        encode_uri_component(&payload.to_string())
    )
}

pub fn parse_sdk_session_identity(value: Option<&str>) -> Option<Value> {
    let raw = value.unwrap_or("").trim();
    let encoded = raw.strip_prefix(SDK_SESSION_ID_PREFIX)?;
    let decoded = decode_uri_component(encoded).ok()?;
    let parsed: RawIdentity = serde_json::from_str(&decoded).ok()?;
    if parsed.v != 1 || parsed.id.is_empty() || parsed.backend.is_empty() {
        return None;
    }
    let mut out = json!({
        "v": 1,
        "id": parsed.id,
        "backend": parsed.backend,
        "binPath": parsed.bin_path,
        "runtime": normalize_sdk_runtime(parsed.runtime.as_deref()),
    });
    if let Some(mode) = normalize_cursor_auth_mode(parsed.auth_mode.as_deref()) {
        out["authMode"] = json!(mode);
    }
    if let Some(mode) = normalize_cursor_cli_mode(parsed.cli_mode.as_deref()) {
        out["cliMode"] = json!(mode);
    }
    Some(out)
}

#[derive(Debug, Deserialize)]
struct RawIdentity {
    v: u8,
    id: String,
    backend: String,
    #[serde(default, rename = "binPath")]
    bin_path: String,
    runtime: Option<String>,
    #[serde(rename = "authMode")]
    auth_mode: Option<String>,
    #[serde(rename = "cliMode")]
    cli_mode: Option<String>,
}

fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn decode_uri_component(value: &str) -> Result<String, ()> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(());
            }
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).map_err(|_| ())?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| ())?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_preserve_codex_runtime_and_default_legacy_values_to_sdk() {
        let encoded = encode_sdk_session_identity("thread-1", Some("codex"), Some("/bin/codex"), Some("app-server"), None, None);
        assert_eq!(
            parse_sdk_session_identity(Some(&encoded)),
            Some(json!({"v": 1, "id": "thread-1", "backend": "codex", "binPath": "/bin/codex", "runtime": "app-server"}))
        );
        let legacy = encode_sdk_session_identity("thread-2", Some("codex"), Some("/bin/codex"), None, None, None);
        let body = decode_uri_component(legacy.strip_prefix(SDK_SESSION_ID_PREFIX).unwrap()).unwrap();
        let mut payload: serde_json::Map<String, Value> = serde_json::from_str(&body).unwrap();
        payload.remove("runtime");
        let without_runtime = format!("{SDK_SESSION_ID_PREFIX}{}", encode_uri_component(&serde_json::Value::Object(payload).to_string()));
        assert_eq!(parse_sdk_session_identity(Some(&without_runtime)).unwrap()["runtime"], "sdk");
    }

    #[test]
    fn identities_preserve_cursor_auth_and_grok_runtimes() {
        let cursor = encode_sdk_session_identity(
            "61668441-bfcb-4795-a575-c46d70ad01fe",
            Some("cursor"),
            Some("/usr/bin/agent"),
            Some("sdk"),
            Some("cli-login"),
            Some("agent"),
        );
        assert_eq!(
            parse_sdk_session_identity(Some(&cursor)),
            Some(json!({
                "v": 1,
                "id": "61668441-bfcb-4795-a575-c46d70ad01fe",
                "backend": "cursor",
                "binPath": "/usr/bin/agent",
                "runtime": "sdk",
                "authMode": "cli-login",
                "cliMode": "agent",
            }))
        );
        assert_eq!(
            parse_sdk_session_identity(Some(&encode_sdk_session_identity("sess-acp", Some("grok"), Some("/usr/bin/grok"), Some("acp"), None, None))).unwrap()["runtime"],
            "acp"
        );
        assert_eq!(
            parse_sdk_session_identity(Some(&encode_sdk_session_identity("sess-json", Some("grok"), Some("/usr/bin/grok"), Some("streaming-json"), None, None))).unwrap()["runtime"],
            "streaming-json"
        );
        assert_eq!(
            parse_sdk_session_identity(Some(&encode_sdk_session_identity("sess-cli", Some("grok"), Some("/usr/bin/grok"), Some("headless"), None, None))).unwrap()["runtime"],
            "streaming-json"
        );
        assert_eq!(normalize_sdk_runtime(Some(" CLI ")), "streaming-json");
        assert_eq!(normalize_cursor_auth_mode(Some("token")), None);
        assert_eq!(normalize_cursor_cli_mode(Some("ask")), Some("ask"));
        assert!(parse_sdk_session_identity(Some("plain-thread")).is_none());
        assert_eq!(encode_sdk_session_identity("plain", None, None, None, None, None), "plain");
    }
}
